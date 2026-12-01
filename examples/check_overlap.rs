//! Destination-overlap and source-queue audits.
#[path = "overlap/forced.rs"]
mod forced;
#[path = "overlap/paired.rs"]
mod paired;
#[path = "overlap/replays.rs"]
mod replays;
#[path = "overlap_source/setup.rs"]
mod setup;
#[path = "overlap_source/forced.rs"]
mod source_forced;
#[path = "overlap_source/paired.rs"]
mod source_paired;
use kv_crossover::{
    BLOCK_TOKENS, TraceRequest,
    kv::BYTES_PER_TOKEN,
    profile::{self, Profile},
    replay::{BlockId, Event, Phase, Replay, WorkerId},
    router::{
        Action, ComputeForecast, CopyForecast, CopyMenu, PROJECTED_PHASE_CAP, RouterView,
        WorkerActivity,
    },
    workload::{Arrival, RequestId, VerifiedFile, sha256_hex},
};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, num::NonZeroU64, path::Path};

const REGISTRATION: &str = "experiments/overlap-v1.toml";
const PROTOCOL: &str = "experiments/overlap-v1.md";
const REGISTRATION_SHA: &str = "a3148023195f63ad2ef019a273c7ddcef76a2a60b878dbf056e31be03015e5d0";
const PROTOCOL_SHA: &str = "31638113b57af5c756579f03f6bf574887ea8eb4bea134a64be330aefb1cef1c";
const NS_PER_MS: u64 = 1_000_000;
const BLOCK_BYTES: u64 = BLOCK_TOKENS as u64 * BYTES_PER_TOKEN;

// All modes read the same sealed inputs; only explicit outcome modes route the probe.
#[derive(Deserialize)]
struct Registration {
    paper: VerifiedFile,
    profile: VerifiedFile,
    limits: Limits,
    grid: Grid,
    comparison: RunBudget,
    criteria: Criteria,
    request: Vec<Row>,
}
#[derive(Deserialize)]
struct Criteria {
    forced_interior_benefit_ms: u64,
    policy_partial_mean_probe_benefit_ms: u64,
    policy_partial_mean_saved_bytes: u64,
    policy_byte_path_max_partial_mean_probe_regression_ms: u64,
    max_cell_probe_regression_ms: u64,
    max_cell_neighbor_p95_gap_regression_ms: u64,
    max_cell_neighbor_max_gap_regression_ms: u64,
    min_cell_on_time_delta: i64,
    max_new_incomplete_ids_per_cell: usize,
}
#[derive(Deserialize)]
struct Limits {
    workers: usize,
    kv_bytes_each: u64,
    context_tokens: usize,
    block_tokens: usize,
    kv_bytes_per_token: u64,
    prefill_chunk_tokens: usize,
    decode_batch_cap: usize,
    projected_phases_per_arrival: usize,
    ttft_target_ms: u64,
    tpot_target_ms: u64,
}
#[derive(Deserialize)]
struct RunBudget {
    reference_menu: CopyMenu,
    comparison_menu: CopyMenu,
    compute_forecast: ComputeForecast,
    link_forecast: String,
    forced_reference_runs: usize,
    forced_branch_runs: usize,
    policy_runs: usize,
}
impl RunBudget {
    fn link_forecast(&self) -> Result<CopyForecast, String> {
        check(
            self.reference_menu == CopyMenu::Longest
                && self.comparison_menu == CopyMenu::Budgeted
                && self.compute_forecast == ComputeForecast::SchedulerAware
                && self.link_forecast == "contention-aware",
            "unregistered menu or forecast",
        )?;
        Ok(CopyForecast::ContentionAware)
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grid {
    destination_busy_input_tokens: Vec<usize>,
    link_bytes_per_second: Vec<NonZeroU64>,
    probe_id: usize,
    neighbor_id: usize,
    busy_id: usize,
    source_busy_id: usize,
    measure_ms: [u64; 2],
    completed_output_mean_at_probe: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: usize,
    at_ms: u64,
    input: Option<usize>,
    output: usize,
    family: u64,
    force_worker: Option<SetupWorker>,
}
#[derive(Clone, Copy, Deserialize)]
enum SetupWorker {
    A,
    B,
}
impl From<SetupWorker> for WorkerId {
    fn from(worker: SetupWorker) -> Self {
        match worker {
            SetupWorker::A => Self::A,
            SetupWorker::B => Self::B,
        }
    }
}

fn check(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}

fn feed(r: &Registration, busy_input: usize) -> Result<Vec<Arrival>, String> {
    let g = &r.grid;
    let [begin, end] = g.measure_ms;
    r.request
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let setup = row.id < g.probe_id;
            check(
                row.id == i + 1
                    && row.force_worker.is_some() == setup
                    && row.input.is_none() == (row.id == g.busy_id)
                    && (if setup {
                        row.at_ms < begin
                    } else {
                        (begin..end).contains(&row.at_ms)
                    })
                    && (i == 0 || r.request[i - 1].at_ms <= row.at_ms)
                    && (row.id != g.probe_id || row.at_ms == begin),
                &format!("request {}: invalid feed order or setup role", row.id),
            )?;
            let input = row.input.unwrap_or(busy_input);
            let mut hashes: Vec<_> = (1..=(input / BLOCK_TOKENS) as u64)
                .map(|block| row.family * 1000 + block)
                .collect();
            if !input.is_multiple_of(BLOCK_TOKENS) {
                hashes.push(row.family * 1000 + 100 + row.id as u64);
            }
            let request = TraceRequest::parse_line(
                &serde_json::json!({
                    "timestamp": row.at_ms, "input_length": input,
                    "output_length": row.output, "hash_ids": hashes,
                })
                .to_string(),
            )?;
            check(
                profile::supported(&request),
                &format!("request {}: unqualified lengths", row.id),
            )?;
            Ok(Arrival {
                id: RequestId(row.id),
                request,
            })
        })
        .collect()
}

fn setup_placement(
    r: &Registration,
    id: RequestId,
    view: &RouterView,
) -> Result<(WorkerId, Action), String> {
    let worker = WorkerId::from(
        r.request[id.0 - 1]
            .force_worker
            .ok_or("missing setup worker")?,
    );
    let action = if view.workers[worker as usize].cached_tokens > 0 {
        Action::Wait
    } else {
        Action::Recompute
    };
    Ok((worker, action))
}

fn check_warmup(g: &Grid, feed: &[Arrival], emitted: &[usize]) -> Result<(), String> {
    let completed: Vec<_> = feed[..g.probe_id - 1]
        .iter()
        .filter(|a| emitted[a.id.0] == a.request.output_length)
        .map(|a| (a.id.0, emitted[a.id.0]))
        .collect();
    let mean = g.completed_output_mean_at_probe;
    check(
        completed == [(1, mean), (2, mean)]
            && emitted[g.busy_id] == 0
            && emitted[g.source_busy_id] == 0,
        "unexpected completions or output before the probe",
    )
}

fn start<'p>(
    r: &Registration,
    feed: &[Arrival],
    rate: NonZeroU64,
    profile: &'p Profile,
) -> Result<(Replay<'p>, RouterView, usize), String> {
    let g = &r.grid;
    // Omit every post-probe job. No witness can run the continuation.
    let mut replay = Replay::new(
        feed[..g.probe_id].to_vec(),
        rate,
        profile,
        r.limits.kv_bytes_each,
    )?;
    let mut emitted = vec![0; g.probe_id + 1];
    while let Some(event) = replay.step()? {
        match event {
            Event::Arrival(id) if id.0 == g.probe_id => {
                check_warmup(g, feed, &emitted)?;
                let view = replay.router_view(id)?;
                return Ok((replay, view, emitted[g.neighbor_id]));
            }
            Event::Arrival(id) => {
                let view = replay.router_view(id)?;
                let (worker, action) = setup_placement(r, id, &view)?;
                replay.place(worker, id, action)?;
            }
            Event::WorkDone(_, Phase::Decode(ids)) => {
                for id in ids {
                    emitted[id.0] += 1;
                }
            }
            Event::WorkDone(..) => (),
            other => return Err(format!("unexpected pre-probe event: {other:?}")),
        }
    }
    Err("probe was not published".into())
}

/// Stop on the decode turn immediately after B's older prefill completes.
/// The probe needs suffix prefill at every cut and cannot have run by then.
fn through_busy_end(
    g: &Grid,
    replay: &mut Replay<'_>,
    copied: &[BlockId],
) -> Result<(u64, Option<u64>, usize), String> {
    let probe = RequestId(g.probe_id);
    let busy = RequestId(g.busy_id);
    let neighbor = RequestId(g.neighbor_id);
    let action = if copied.is_empty() {
        Action::Recompute
    } else {
        Action::Transfer {
            prefix_blocks: copied.len(),
        }
    };
    replay.place(WorkerId::B, probe, action)?;
    let (mut receipt, mut count, mut neighbor_steps) = (None, 0, 0);
    while let Some(event) = replay.step()? {
        let now = replay.now_ns();
        match event {
            Event::BlockReceived(WorkerId::B, block) => {
                check(
                    copied.get(count) == Some(&block) && *receipt.get_or_insert(now) == now,
                    "receipt is not the registered prefix in one batch",
                )?;
                count += 1;
            }
            Event::WorkDone(WorkerId::B, Phase::Decode(ids)) => {
                check(!ids.contains(&probe), "witness reached focal decode")?;
                neighbor_steps += usize::from(ids.contains(&neighbor));
                if ids.contains(&busy) {
                    check(
                        ids.contains(&neighbor) && (count == 0 || count == copied.len()),
                        "missing neighbor or partial batch at busy end",
                    )?;
                    return Ok((now, receipt, neighbor_steps));
                }
            }
            Event::WorkDone(_, Phase::Prefill { id, .. }) if id == probe => {
                return Err("witness reached focal prefill".into());
            }
            Event::WorkDone(..) => (),
            other => return Err(format!("unexpected busy-interval event: {other:?}")),
        }
    }
    Err("B's busy marker was not reached".into())
}

fn check_probe(g: &Grid, view: &RouterView, blocks: usize) -> Result<(), String> {
    let [a, b] = &view.workers;
    check(
        a.can_admit_local
            && b.can_admit_local
            && a.cached_tokens == blocks * BLOCK_TOKENS
            && blocks == 12
            && b.cached_tokens == 0
            && view.input_tokens > a.cached_tokens
            && view.transfers.is_empty()
            && a.copy_plans(CopyMenu::Budgeted).is_empty()
            && b.copy_plans(CopyMenu::Longest).len() == 1,
        "expected A local, B cold, and only B extensions on an idle link",
    )?;
    let plans = b.copy_plans(CopyMenu::Budgeted);
    check(
        plans.len() == blocks
            && plans.iter().enumerate().all(|(i, p)| {
                p.prefix_blocks == i + 1
                    && p.new_bytes == (i as u64 + 1) * BLOCK_BYTES
                    && p.joined_batches.is_empty()
            }),
        "expected each positive B cut to send one new batch",
    )?;
    check(
        a.schedule
            .prefill
            .iter()
            .map(|j| j.id.0)
            .eq([g.source_busy_id])
            && b.schedule.prefill.iter().map(|j| j.id.0).eq([g.busy_id])
            && a.schedule.decode.is_empty()
            && b.schedule.decode.iter().map(|j| j.id.0).eq([g.neighbor_id])
            && a.schedule.pending.is_empty()
            && b.schedule.pending.is_empty()
            && matches!(a.schedule.activity, WorkerActivity::Running(_))
            && matches!(b.schedule.activity, WorkerActivity::Running(_)),
        "unexpected probe queues or activity",
    )
}

#[derive(Serialize)]
struct CutWitness {
    cut_blocks: usize,
    required_idle_link_tick_ns: u64,
    witnessed_receipt_by_busy_end_ns: Option<u64>,
}
#[derive(Serialize)]
struct Witness {
    busy_prompt_tokens: usize,
    rate_bytes_per_second: NonZeroU64,
    neighbor_tokens_at_probe: usize,
    neighbor_tokens_at_busy_end: usize,
    reference_busy_end_ns: u64,
    overlap_category: &'static str,
    covered_b_cuts: usize,
    longest_phase_bound: usize,
    budgeted_phase_bound: usize,
    cuts: Vec<CutWitness>,
}

fn verify_grid(r: &Registration, profile: &Profile) -> Result<Vec<u8>, String> {
    let witnesses = witness_grid(r, profile)?;
    let mut out = csv::Writer::from_writer(Vec::new());
    out.write_record([
        "busy_prompt_tokens",
        "rate_bytes_per_second",
        "neighbor_tokens_at_probe",
        "neighbor_tokens_at_busy_end",
        "reference_busy_end_ns",
        "cut_blocks",
        "required_idle_link_tick_ns",
        "witnessed_receipt_by_busy_end_ns",
        "overlap_category",
        "longest_phase_bound",
        "budgeted_phase_bound",
    ])
    .map_err(|e| e.to_string())?;
    for w in witnesses {
        for c in w.cuts {
            out.serialize((
                w.busy_prompt_tokens,
                w.rate_bytes_per_second,
                w.neighbor_tokens_at_probe,
                w.neighbor_tokens_at_busy_end,
                w.reference_busy_end_ns,
                c.cut_blocks,
                c.required_idle_link_tick_ns,
                c.witnessed_receipt_by_busy_end_ns,
                w.overlap_category,
                w.longest_phase_bound,
                w.budgeted_phase_bound,
            ))
            .map_err(|e| e.to_string())?;
        }
    }
    out.into_inner().map_err(|e| e.to_string())
}

fn witness_grid(r: &Registration, profile: &Profile) -> Result<Vec<Witness>, String> {
    let g = &r.grid;
    let mut regimes = [false; 3];
    let (mut branches, mut previous_busy) = (0, 0);
    let mut cells = Vec::new();
    let mut matched = None;
    for &busy_input in &g.destination_busy_input_tokens {
        let feed = feed(r, busy_input)?;
        let probe = &feed[g.probe_id - 1].request;
        let blocks = BlockId::prompt(probe);
        let next_arrival_ns = feed[g.probe_id].request.arrival_ms * NS_PER_MS;
        let mut row_busy = None;
        for &rate in &g.link_bytes_per_second {
            let (mut replay, view, emitted) = start(r, &feed, rate, profile)?;
            check_probe(g, &view, blocks.len())?;
            let [a, b] = &view.workers;
            let common = (
                a.clone(),
                b.schedule.activity.clone(),
                b.schedule.turn,
                b.schedule.decode.clone(),
                emitted,
            );
            check(
                matched.get_or_insert_with(|| common.clone()) == &common,
                "source availability or observed neighbor state changed across cells",
            )?;
            let (end, receipt, steps) = through_busy_end(g, &mut replay, &[])?;
            let at = view.observed_at_ns;
            let neighbor_at_end = steps + emitted;
            check(
                at < end
                    && end < next_arrival_ns
                    && receipt.is_none()
                    && neighbor_at_end < feed[g.neighbor_id - 1].request.output_length,
                "busy end does not precede continuation with neighbor still alive",
            )?;
            check(
                end == *row_busy.get_or_insert(end) && end > previous_busy,
                "busy end is not distinct by work or depends on link rate",
            )?;

            let chunks = |n: usize| n.div_ceil(profile::CHUNK);
            let a_phases = 2
                * (chunks(feed[g.source_busy_id - 1].request.input_length)
                    + chunks(probe.input_length - a.cached_tokens))
                + 1;
            let b_phases = 2 * (chunks(busy_input) + chunks(probe.input_length))
                + 1
                + g.completed_output_mean_at_probe; // up to this many decode-only steps while waiting
            let longest = a_phases + 2 * b_phases;
            let budgeted = a_phases + (blocks.len() + 1) * b_phases;
            check(
                budgeted < PROJECTED_PHASE_CAP,
                "unsafe common probe phase bound",
            )?;

            let idle_tick = |k| at + (k as u64 * BLOCK_BYTES * 1_000_000_000).div_ceil(rate.get());
            let covered = (1..=blocks.len()).filter(|&k| idle_tick(k) <= end).count();
            let (regime, label) = if covered == 0 {
                (0, "none")
            } else if covered == blocks.len() {
                (2, "all")
            } else {
                (1, "some")
            };
            regimes[regime] = true;
            let mut cuts = Vec::new();
            for k in 1..=blocks.len() {
                let required = idle_tick(k);
                // No exact ties in this grid. Never step past the marker to
                // search for a receipt, as that could start focal prefill.
                check(required != end, "unexpected exact receipt / busy-end tie")?;
                let (mut branch, branch_view, branch_emitted) = start(r, &feed, rate, profile)?;
                check(
                    branch_view == view && branch_emitted == emitted,
                    "witness setup changed across cuts",
                )?;
                let (branch_end, receipt, branch_steps) =
                    through_busy_end(g, &mut branch, &blocks[..k])?;
                check(
                    branch_end == end
                        && branch_steps == steps
                        && receipt == (required < end).then_some(required),
                    &format!(
                        "B input {busy_input}, rate {rate}, cut {k}: receipt/busy witness disagrees with idle-link clock"
                    ),
                )?;
                cuts.push(CutWitness {
                    cut_blocks: k,
                    required_idle_link_tick_ns: required,
                    witnessed_receipt_by_busy_end_ns: receipt,
                });
            }
            cells.push(Witness {
                busy_prompt_tokens: busy_input,
                rate_bytes_per_second: rate,
                neighbor_tokens_at_probe: emitted,
                neighbor_tokens_at_busy_end: neighbor_at_end,
                reference_busy_end_ns: end,
                overlap_category: label,
                covered_b_cuts: covered,
                longest_phase_bound: longest,
                budgeted_phase_bound: budgeted,
                cuts,
            });
            branches += blocks.len() + 2;
        }
        previous_busy = row_busy.ok_or("missing busy row")?;
    }
    let budget = &r.comparison;
    check(
        regimes == [true; 3]
            && branches == budget.forced_branch_runs
            && cells.len() == budget.forced_reference_runs
            && cells.len() * 2 == budget.policy_runs,
        "missing overlap control or mismatched run budget",
    )?;
    Ok(cells)
}

fn sealed(path: &Path, sha: &str) -> Result<String, String> {
    let bytes = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    check(
        sha256_hex(&bytes) == sha,
        &format!(
            "{}: frozen overlap protocol SHA-256 mismatch",
            path.display()
        ),
    )?;
    Ok(bytes)
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    type Audit = fn(&Registration, &Profile) -> Result<Vec<u8>, String>;
    let mode: Option<Audit> = match first.as_deref().and_then(|arg| arg.to_str()) {
        Some("--forced") => Some(forced::run),
        Some("--source-forced") => Some(source_forced::run),
        Some("--source-paired") => Some(source_paired::run),
        Some("--paired") => Some(paired::run),
        _ => None,
    };
    let path =
        if mode.is_some() { args.next() } else { first }.unwrap_or_else(|| REGISTRATION.into());
    check(
        args.next().is_none(),
        "usage: check_overlap [--forced | --paired | --source-forced | --source-paired] [destination-registration.toml]",
    )?;
    let registration = sealed(Path::new(&path), REGISTRATION_SHA)?;
    sealed(Path::new(PROTOCOL), PROTOCOL_SHA)?;
    let r: Registration = toml::from_str(&registration).map_err(|e| e.to_string())?;
    let l = &r.limits;
    check(
        l.workers == 2
            && l.context_tokens == profile::CONTEXT
            && l.prefill_chunk_tokens == profile::CHUNK
            && l.decode_batch_cap == profile::BATCH
            && l.block_tokens == BLOCK_TOKENS
            && l.kv_bytes_per_token == BYTES_PER_TOKEN
            && l.projected_phases_per_arrival == PROJECTED_PHASE_CAP,
        "registered limits do not match the replay",
    )?;
    let root = Path::new(".");
    r.paper.read(root)?;
    let profile = Profile::load(&r.profile, root)?;
    let audit = mode.unwrap_or(verify_grid)(&r, &profile)?;
    std::io::stdout()
        .lock()
        .write_all(&audit)
        .map_err(|e| e.to_string())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("overlap study: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
