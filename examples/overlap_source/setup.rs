//! Source-queue overlap registration witness. No scoring, probe service or continuation.
use kv_crossover::{
    BLOCK_TOKENS, TraceRequest,
    kv::BYTES_PER_TOKEN,
    profile::{self, Profile},
    replay::{BlockId, Event, Phase, Replay, WorkerId},
    router::{
        Action, CopyMenu, PROJECTED_PHASE_CAP, PhaseShape, RouterView, WorkerActivity, WorkerView,
    },
    workload::{Arrival, RequestId, VerifiedFile, sha256_hex},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, num::NonZeroU64, path::Path};

const REGISTRATION: &str = "experiments/overlap-source-v1.toml";
const PROTOCOL: &str = "experiments/overlap-source-v1.md";
pub(super) const REGISTRATION_SHA: &str =
    "2a920cb93575e9dee0dad3b357620211b382d77eaccf5b0576bdf121482110a1";
const PROTOCOL_SHA: &str = "86bc699427c1bcdff4bef296e139c3fea3acd0467680981dad15fbf4124c1f87";
const MS: u64 = 1_000_000;
const BLOCK_BYTES: u64 = BLOCK_TOKENS as u64 * BYTES_PER_TOKEN;
const SHARED_BLOCKS: usize = 12;

#[derive(Deserialize)]
struct Registration {
    version: u32,
    destination_registration: VerifiedFile,
    destination_protocol: VerifiedFile,
    precursor: Precursor,
    level: Vec<Level>,
    comparison: Budget,
}
#[derive(Deserialize)]
struct Precursor {
    id: usize,
    worker: SetupWorker,
    input: usize,
    output: usize,
    family: u64,
    service_ns: u64,
}
#[derive(Deserialize)]
struct Level {
    name: String,
    added_wait_fifths: Option<u64>,
    precursor_at_ms: Option<u64>,
    source_busy_end_ns: u64,
}
impl Level {
    fn map_id(&self, original: usize) -> RequestId {
        RequestId(original + usize::from(self.precursor_at_ms.is_some() && original >= 3))
    }
}
#[derive(Deserialize)]
struct Budget {
    forced_reference_runs: usize,
    forced_branch_runs: usize,
    policy_runs: usize,
    primary_levels: Vec<String>,
    primary_overlap: String,
}

// All inherited fields come from a byte-pinned manifest. Read only the setup
// subset; neither the reference policy nor its scorer is used in this tool.
#[derive(Deserialize)]
struct DestinationRegistration {
    paper: VerifiedFile,
    profile: VerifiedFile,
    limits: Limits,
    grid: Grid,
    request: Vec<Row>,
}
#[derive(Deserialize)]
struct Limits {
    kv_bytes_each: u64,
    context_tokens: usize,
    prefill_chunk_tokens: usize,
    decode_batch_cap: usize,
    projected_phases_per_arrival: usize,
}
#[derive(Deserialize)]
struct Grid {
    destination_busy_input_tokens: Vec<usize>,
    link_bytes_per_second: Vec<NonZeroU64>,
    probe_id: usize,
    source_busy_id: usize,
    busy_id: usize,
    neighbor_id: usize,
    measure_ms: [u64; 2],
    completed_output_mean_at_probe: usize,
}
#[derive(Deserialize)]
struct Row {
    id: usize,
    at_ms: u64,
    input: Option<usize>,
    output: usize,
    family: u64,
    force_worker: Option<SetupWorker>,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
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

fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}

fn arrival(row: &Row, id: RequestId, busy_input: usize) -> Result<Arrival, String> {
    let input = row.input.unwrap_or(busy_input);
    let mut hashes: Vec<_> = (1..=(input / BLOCK_TOKENS) as u64)
        .map(|block| row.family * 1000 + block)
        .collect();
    if !input.is_multiple_of(BLOCK_TOKENS) {
        // Keep original identities even for the non-reusable tail in mapped rows.
        hashes.push(row.family * 1000 + 100 + row.id as u64);
    }
    let request = TraceRequest::parse_line(
        &serde_json::json!({
            "timestamp": row.at_ms, "input_length": input,
            "output_length": row.output, "hash_ids": hashes,
        })
        .to_string(),
    )?;
    require(
        profile::supported(&request),
        &format!("ID {}: unqualified lengths", id.0),
    )?;
    Ok(Arrival { id, request })
}

pub(super) struct Feed {
    pub(super) arrivals: Vec<Arrival>,
    pub(super) setup: Vec<WorkerId>,
    pub(super) probe: RequestId,
    pub(super) source_blocker: RequestId,
    pub(super) b_blocker: RequestId,
    pub(super) neighbor: RequestId,
    precursor: Option<RequestId>,
}

fn feed(
    r: &DestinationRegistration,
    p: &Precursor,
    level: &Level,
    busy_input: usize,
) -> Result<Feed, String> {
    let g = &r.grid;
    let mut arrivals = Vec::new();
    let mut setup = Vec::new();
    for row in &r.request {
        require(
            row.force_worker.is_some() == (row.id < g.probe_id)
                && row.input.is_none() == (row.id == g.busy_id),
            &format!(
                "original ID {}: unexpected setup role or prompt length",
                row.id
            ),
        )?;
        if row.id == p.id
            && let Some(at_ms) = level.precursor_at_ms
        {
            let precursor = Row {
                id: p.id,
                at_ms,
                input: Some(p.input),
                output: p.output,
                family: p.family,
                force_worker: Some(p.worker),
            };
            arrivals.push(arrival(&precursor, RequestId(p.id), busy_input)?);
            setup.push(p.worker.into());
        }
        arrivals.push(arrival(row, level.map_id(row.id), busy_input)?);
        if let Some(worker) = row.force_worker {
            setup.push(worker.into());
        }
    }
    let probe = level.map_id(g.probe_id);
    require(
        setup.len() + 1 == probe.0
            && arrivals.iter().enumerate().all(|(i, a)| a.id.0 == i + 1)
            && arrivals
                .windows(2)
                .all(|w| w[0].request.arrival_ms <= w[1].request.arrival_ms)
            && arrivals[probe.0 - 1].request.arrival_ms == g.measure_ms[0]
            && arrivals.len() - setup.len() == 5
            && arrivals[setup.len()..]
                .iter()
                .all(|a| (g.measure_ms[0]..g.measure_ms[1]).contains(&a.request.arrival_ms)),
        "unexpected feed order or measurement cohort",
    )?;
    Ok(Feed {
        arrivals,
        setup,
        probe,
        source_blocker: level.map_id(g.source_busy_id),
        b_blocker: level.map_id(g.busy_id),
        neighbor: level.map_id(g.neighbor_id),
        precursor: level.precursor_at_ms.map(|_| RequestId(p.id)),
    })
}

fn isolated_service(profile: &Profile, input: usize) -> Result<u64, String> {
    let mut time = profile.decode_ns(&[input])?;
    for cached in (0..input).step_by(profile::CHUNK) {
        time += profile.prefill_ns(cached, (input - cached).min(profile::CHUNK))?;
    }
    Ok(time)
}

// Round a time with denominator 5 (in ns) to the nearest ms, ties earlier.
fn ladder_arrival_ms(blocker_ms: u64, service_ns: u64, wait_fifths: u64) -> u64 {
    (5 * blocker_ms * MS - (5 - wait_fifths) * service_ns + (5 * MS - 1) / 2) / (5 * MS)
}

fn verify_ladder(
    reg: &Registration,
    base: &DestinationRegistration,
    profile: &Profile,
) -> Result<(), String> {
    let p = &reg.precursor;
    let g = &base.grid;
    let blocker = &base.request[g.source_busy_id - 1];
    let neighbor_tick = base.request[g.neighbor_id - 1].at_ms;
    let baseline_end = blocker.at_ms * MS
        + isolated_service(profile, blocker.input.ok_or("missing source input")?)?;
    let service = isolated_service(profile, p.input)?;
    require(
        reg.version == 1
            && p.id == g.neighbor_id
            && p.id == 3
            && p.worker == SetupWorker::A
            && p.input == profile::CONTEXT - 1
            && p.output == 1
            && base.request.iter().all(|row| row.family != p.family)
            && service == p.service_ns
            && reg.level.len() == 3,
        "invalid source-queue registration or precursor service time",
    )?;
    for (level, (name, fifths)) in reg.level.iter().zip([
        ("original", None),
        ("two_fifths", Some(2)),
        ("four_fifths", Some(4)),
    ]) {
        let at_ms = fifths.map(|w| ladder_arrival_ms(blocker.at_ms, service, w));
        let added_ns = at_ms.map_or(0, |at| at * MS + service - blocker.at_ms * MS);
        require(
            name == level.name
                && fifths == level.added_wait_fifths
                && at_ms == level.precursor_at_ms
                && at_ms.is_none_or(|at| at < neighbor_tick)
                && level.source_busy_end_ns == baseline_end + added_ns
                && level.source_busy_end_ns > g.measure_ms[0] * MS,
            &format!(
                "{}: ineligible precursor arrival or source busy-end tick",
                level.name
            ),
        )?;
    }
    Ok(())
}

type WorkHistory = Vec<(u64, Phase)>;

#[derive(Debug, PartialEq, Eq)]
struct Setup {
    view: RouterView,
    emitted: Vec<usize>,
    b_history: WorkHistory,
}

fn start<'p>(
    f: &Feed,
    profile: &'p Profile,
    kv_bytes: u64,
    rate: NonZeroU64,
    mean: usize,
) -> Result<(Replay<'p>, Setup), String> {
    // Include the probe only as an arrival. No continuation even in the heap.
    let mut replay = Replay::new(f.arrivals[..f.probe.0].to_vec(), rate, profile, kv_bytes)?;
    let mut emitted = vec![0; f.probe.0];
    let mut b_history = Vec::new();
    while let Some(event) = replay.step()? {
        match event {
            Event::Arrival(id) if id == f.probe => {
                require(
                    emitted[1..].iter().enumerate().all(|(i, &count)| {
                        let a = &f.arrivals[i];
                        match a.id.0 {
                            1 | 2 => count == mean && count == a.request.output_length,
                            _ if a.id == f.neighbor => {
                                count == 9 && count < a.request.output_length
                            }
                            _ => count == 0,
                        }
                    }),
                    "only the two warm-ups should complete, with neighbor still decoding",
                )?;
                let view = replay.router_view(id)?;
                return Ok((
                    replay,
                    Setup {
                        view,
                        emitted,
                        b_history,
                    },
                ));
            }
            Event::Arrival(id) => {
                let worker = f.setup[id.0 - 1];
                let view = replay.router_view(id)?;
                let action = if view.workers[worker as usize].cached_tokens > 0 {
                    Action::Wait
                } else {
                    Action::Recompute
                };
                replay.place(worker, id, action)?;
            }
            Event::WorkDone(worker, phase) => {
                if let Phase::Decode(ids) = &phase {
                    for id in ids {
                        emitted[id.0] += 1;
                    }
                }
                if worker == WorkerId::B {
                    b_history.push((replay.now_ns(), phase));
                }
            }
            other => return Err(format!("unexpected pre-probe event: {other:?}")),
        }
    }
    Err("no probe arrival".into())
}

fn check_view(f: &Feed, view: &RouterView) -> Result<(), String> {
    let [a, b] = &view.workers;
    let b_plans = b.copy_plans(CopyMenu::Budgeted);
    require(
        view.transfers.is_empty()
            && a.can_admit_local
            && b.can_admit_local
            && a.cached_tokens == SHARED_BLOCKS * BLOCK_TOKENS
            && b.cached_tokens == 0
            && view.input_tokens > a.cached_tokens
            && a.copy_plans(CopyMenu::Budgeted).is_empty()
            && b.copy_plans(CopyMenu::Longest) == &b_plans[b_plans.len().saturating_sub(1)..]
            && b_plans.len() == SHARED_BLOCKS
            && b_plans.iter().enumerate().all(|(i, p)| {
                p.prefix_blocks == i + 1
                    && p.resident_blocks == 0
                    && p.new_bytes == (i as u64 + 1) * BLOCK_BYTES
                    && p.joined_batches.is_empty()
            }),
        "expected A/12 and B/0..12 on an idle link",
    )?;
    require(
        a.schedule
            .prefill
            .iter()
            .map(|j| j.id)
            .eq(f.precursor.into_iter().chain([f.source_blocker]))
            && a.schedule.decode.is_empty()
            && a.schedule.pending.is_empty()
            && b.schedule.prefill.iter().map(|j| j.id).eq([f.b_blocker])
            && b.schedule.decode.iter().map(|j| j.id).eq([f.neighbor])
            && b.schedule.pending.is_empty()
            && [a, b]
                .iter()
                .all(|w| matches!(w.schedule.activity, WorkerActivity::Running(_))),
        "unexpected setup queues or worker activity",
    )
}

fn phase_bounds(view: &RouterView, mean: usize) -> Result<[usize; 2], String> {
    let [a, b] = &view.workers;
    let chunks = |n: usize| n.div_ceil(profile::CHUNK);
    let setup_chunks = |w: &WorkerView| {
        w.schedule
            .prefill
            .iter()
            .map(|j| chunks(j.input_tokens - j.processed_tokens))
            .sum::<usize>()
    };
    // Counts the running chunk if any. A's probe is immediately ready; B's
    // older jobs fit in one decode batch for at most `mean` extra idle-prefill turns.
    let a_phases = 2 * (setup_chunks(a) + chunks(view.input_tokens - a.cached_tokens)) + 1;
    let b_phases = 2 * (setup_chunks(b) + chunks(view.input_tokens)) + 1 + mean;
    let longest = a_phases + 2 * b_phases;
    let budgeted = a_phases + (SHARED_BLOCKS + 1) * b_phases;
    require(
        budgeted < PROJECTED_PHASE_CAP,
        "common probe phase bound reaches shared cap",
    )?;
    Ok([longest, budgeted])
}

fn source_end(f: &Feed, replay: &mut Replay<'_>, expected: u64) -> Result<u64, String> {
    let mut precursor_done = f.precursor.is_none();
    // Do not place the probe on either worker. The marker isolates A setup,
    // even when the reference tick is later than the first continuation arrival.
    while let Some(event) = replay.step()? {
        match event {
            Event::WorkDone(WorkerId::A, Phase::Decode(ids)) => {
                if ids == [f.source_blocker] && precursor_done {
                    let end = replay.now_ns();
                    require(
                        end == expected,
                        &format!("source marker at {end} ns, expected {expected} ns"),
                    )?;
                    return Ok(end);
                }
                require(
                    !precursor_done && ids.len() == 1 && ids.first().copied() == f.precursor,
                    "unexpected source decode order",
                )?;
                precursor_done = true;
            }
            Event::WorkDone(..) => (),
            other => return Err(format!("unexpected event with probe unplaced: {other:?}")),
        }
    }
    Err("missing source busy marker".into())
}

struct BMarker {
    history: WorkHistory,
    tick: u64,
    receipt: Option<u64>,
    neighbor_steps: usize,
}

fn b_end(f: &Feed, replay: &mut Replay<'_>, copied: &[BlockId]) -> Result<BMarker, String> {
    let action = if copied.is_empty() {
        Action::Recompute
    } else {
        Action::Transfer {
            prefix_blocks: copied.len(),
        }
    };
    replay.place(WorkerId::B, f.probe, action)?;
    let mut marker = BMarker {
        history: Vec::new(),
        tick: 0,
        receipt: None,
        neighbor_steps: 0,
    };
    let mut received = 0;
    while let Some(event) = replay.step()? {
        let now = replay.now_ns();
        match event {
            Event::BlockReceived(WorkerId::B, block) => {
                require(
                    copied.get(received) == Some(&block)
                        && *marker.receipt.get_or_insert(now) == now,
                    "unexpected B receipt or split batch",
                )?;
                received += 1;
            }
            Event::WorkDone(WorkerId::B, phase) => {
                let at_end = match &phase {
                    Phase::Prefill { id, .. } => {
                        require(*id == f.b_blocker, "witness reached non-setup prefill")?;
                        false
                    }
                    Phase::Decode(ids) => {
                        require(
                            ids.contains(&f.neighbor)
                                && ids.iter().all(|id| *id == f.neighbor || *id == f.b_blocker),
                            "witness reached non-setup decode or lost neighbor",
                        )?;
                        marker.neighbor_steps += 1;
                        ids.contains(&f.b_blocker)
                    }
                };
                marker.history.push((now, phase));
                if at_end {
                    require(
                        received == 0 || received == copied.len(),
                        "partial batch at marker",
                    )?;
                    marker.tick = now;
                    return Ok(marker);
                }
            }
            Event::WorkDone(WorkerId::A, _) => (),
            other => return Err(format!("unexpected event before B marker: {other:?}")),
        }
    }
    Err("missing B busy marker".into())
}

// Translate baseline IDs into the elevated feed, keeping all other fields of
// the destination view and ordered B work history for exact comparison.
fn mapped_b_view(mut b: WorkerView, level: &Level) -> WorkerView {
    let s = &mut b.schedule;
    for j in s.prefill.iter_mut().chain(&mut s.decode) {
        j.id = level.map_id(j.id.0);
    }
    if let WorkerActivity::Running(phase) = &mut s.activity {
        match &mut phase.shape {
            PhaseShape::Prefill { id, .. } => *id = level.map_id(id.0),
            PhaseShape::Decode(batch) => batch.iter_mut().for_each(|d| d.id = level.map_id(d.id.0)),
        }
    }
    b
}

fn mapped_b_history(mut history: WorkHistory, level: &Level) -> WorkHistory {
    for (_, phase) in &mut history {
        match phase {
            Phase::Prefill { id, .. } => *id = level.map_id(id.0),
            Phase::Decode(ids) => ids.iter_mut().for_each(|id| *id = level.map_id(id.0)),
        }
    }
    history
}

#[derive(PartialEq, Eq, Serialize)]
pub(super) struct Cut {
    pub(super) blocks: usize,
    pub(super) idle_link_tick_ns: u64,
    pub(super) receipt_by_b_marker_ns: Option<u64>,
}
#[derive(Serialize)]
pub(super) struct Cell<'a> {
    pub(super) source_level: &'a str,
    precursor_at_ms: Option<u64>,
    pub(super) b_input: usize,
    pub(super) bytes_per_second: NonZeroU64,
    probe_id: usize,
    neighbor_id: usize,
    probe_ns: u64,
    pub(super) source_busy_end_ns: u64,
    pub(super) b_busy_end_ns: u64,
    pub(super) neighbor_tokens_at_probe: usize,
    pub(super) neighbor_tokens_at_b_marker: usize,
    pub(super) covered_b_cuts: usize,
    pub(super) overlap: &'static str,
    pub(super) longest_phase_bound: usize,
    pub(super) budgeted_phase_bound: usize,
    pub(super) cuts: Vec<Cut>,
    pub(super) b_work_through_marker: WorkHistory,
    #[serde(skip)]
    pub(super) view: RouterView,
}

fn witness_cell<'a>(
    f: &Feed,
    profile: &Profile,
    kv_bytes: u64,
    mean: usize,
    level: &'a Level,
    input: usize,
    rate: NonZeroU64,
) -> Result<Cell<'a>, String> {
    let start = || start(f, profile, kv_bytes, rate, mean);
    let (mut replay, setup) = start()?;
    check_view(f, &setup.view)?;
    let source_tick = source_end(f, &mut replay, level.source_busy_end_ns)?;
    let [longest, budgeted] = phase_bounds(&setup.view, mean)?;
    let probe_ns = setup.view.observed_at_ns;
    let blocks = BlockId::prompt(&f.arrivals[f.probe.0 - 1].request);
    let next_arrival = f.arrivals[f.probe.0].request.arrival_ms * MS;

    let b_witness = |prefix: &[BlockId]| -> Result<BMarker, String> {
        let (mut replay, branch_setup) = start()?;
        require(branch_setup == setup, "setup changed across cut witnesses")?;
        b_end(f, &mut replay, prefix).map_err(|e| format!("B/{}: {e}", prefix.len()))
    };
    let zero = b_witness(&[])?;
    require(
        probe_ns < zero.tick && zero.tick < next_arrival,
        "invalid zero-copy B marker",
    )?;
    let mut cuts = Vec::new();
    for k in 1..=blocks.len() {
        let marker = b_witness(&blocks[..k])?;
        let idle_tick = probe_ns + (k as u64 * BLOCK_BYTES * 1_000_000_000).div_ceil(rate.get());
        // No exact ties in this immutable grid. Never step beyond the marker.
        require(
            idle_tick != zero.tick
                && marker.tick == zero.tick
                && marker.history == zero.history
                && marker.receipt == (idle_tick < zero.tick).then_some(idle_tick),
            &format!("B/{k}: receipt or busy history disagrees with reference"),
        )?;
        cuts.push(Cut {
            blocks: k,
            idle_link_tick_ns: idle_tick,
            receipt_by_b_marker_ns: marker.receipt,
        });
    }
    let emitted = setup.emitted[f.neighbor.0];
    let at_marker = emitted + zero.neighbor_steps;
    require(
        at_marker < f.arrivals[f.neighbor.0 - 1].request.output_length,
        "neighbor finished before B marker",
    )?;
    let covered = cuts
        .iter()
        .filter(|c| c.receipt_by_b_marker_ns.is_some())
        .count();
    let overlap = match covered {
        0 => "none",
        SHARED_BLOCKS => "all",
        _ => "some",
    };
    let mut history = setup.b_history;
    history.extend(zero.history);
    Ok(Cell {
        source_level: &level.name,
        precursor_at_ms: level.precursor_at_ms,
        b_input: input,
        bytes_per_second: rate,
        probe_id: f.probe.0,
        neighbor_id: f.neighbor.0,
        probe_ns,
        source_busy_end_ns: source_tick,
        b_busy_end_ns: zero.tick,
        neighbor_tokens_at_probe: emitted,
        neighbor_tokens_at_b_marker: at_marker,
        covered_b_cuts: covered,
        overlap,
        longest_phase_bound: longest,
        budgeted_phase_bound: budgeted,
        cuts,
        b_work_through_marker: history,
        view: setup.view,
    })
}

fn grid<'a>(
    reg: &'a Registration,
    base: &DestinationRegistration,
    profile: &Profile,
) -> Result<Vec<Cell<'a>>, String> {
    verify_ladder(reg, base, profile)?;
    let g = &base.grid;
    let mut cells = Vec::<Cell>::new();
    let mut baseline = BTreeMap::new();
    for (level_idx, level) in reg.level.iter().enumerate() {
        let mut source_view = None;
        let mut regimes = BTreeMap::new();
        for &input in &g.destination_busy_input_tokens {
            let f = feed(base, &reg.precursor, level, input)?;
            for &rate in &g.link_bytes_per_second {
                let cell = witness_cell(
                    &f,
                    profile,
                    base.limits.kv_bytes_each,
                    g.completed_output_mean_at_probe,
                    level,
                    input,
                    rate,
                )
                .map_err(|e| format!("{}, B input {input}, rate {rate}: {e}", level.name))?;
                let [a, b] = &cell.view.workers;
                require(
                    a == source_view.get_or_insert_with(|| a.clone()),
                    "source view varies within a source level",
                )?;
                if level_idx == 0 {
                    baseline.insert((input, rate), cells.len());
                } else {
                    let old = &cells[baseline[&(input, rate)]];
                    require(
                        *b == mapped_b_view(old.view.workers[1].clone(), level)
                            && cell.b_work_through_marker
                                == mapped_b_history(old.b_work_through_marker.clone(), level)
                            && cell.b_busy_end_ns == old.b_busy_end_ns
                            && cell.neighbor_tokens_at_b_marker == old.neighbor_tokens_at_b_marker
                            && cell.cuts == old.cuts,
                        &format!(
                            "{}, B input {input}, rate {rate}: B view, history or receipts differ after ID mapping",
                            level.name
                        ),
                    )?;
                }
                *regimes.entry(cell.overlap).or_insert(0) += 1;
                cells.push(cell);
            }
        }
        require(
            regimes == BTreeMap::from([("none", 5), ("some", 9), ("all", 4)]),
            &format!(
                "{}: destination overlap coverage differs from baseline",
                level.name
            ),
        )?;
    }
    let b = &reg.comparison;
    require(
        cells.len() == b.forced_reference_runs
            && cells.iter().map(|c| c.cuts.len() + 2).sum::<usize>() == b.forced_branch_runs
            && 2 * cells.len() == b.policy_runs
            && b.primary_levels == ["two_fifths", "four_fifths"]
            && b.primary_overlap == "some"
            && cells
                .iter()
                .filter(|c| {
                    b.primary_levels.iter().any(|l| l == c.source_level)
                        && c.overlap == b.primary_overlap
                })
                .count()
                == 18,
        "missing control or mismatched run budget / primary slice",
    )?;
    Ok(cells)
}

fn sealed(path: &str, expected: &str) -> Result<String, String> {
    let bytes = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    require(
        sha256_hex(&bytes) == expected,
        &format!("{path}: frozen source-queue protocol SHA-256 mismatch"),
    )?;
    Ok(bytes)
}

pub(super) struct Inputs {
    reg: Registration,
    base: DestinationRegistration,
    pub(super) profile: Profile,
}
impl Inputs {
    pub(super) fn witnesses(&self) -> Result<Vec<Cell<'_>>, String> {
        grid(&self.reg, &self.base, &self.profile)
    }

    pub(super) fn is_primary(&self, witness: &Cell<'_>) -> bool {
        let b = &self.reg.comparison;
        b.primary_overlap == witness.overlap
            && b.primary_levels.iter().any(|l| l == witness.source_level)
    }

    pub(super) fn feed(&self, witness: &Cell<'_>) -> Result<Feed, String> {
        let level = self
            .reg
            .level
            .iter()
            .find(|l| l.name == witness.source_level)
            .ok_or("unknown source level")?;
        feed(&self.base, &self.reg.precursor, level, witness.b_input)
    }
}

pub(super) fn load() -> Result<Inputs, String> {
    let raw = sealed(REGISTRATION, REGISTRATION_SHA)?;
    sealed(PROTOCOL, PROTOCOL_SHA)?;
    let reg: Registration = toml::from_str(&raw).map_err(|e| format!("{REGISTRATION}: {e}"))?;
    let root = Path::new(".");
    reg.destination_protocol.read(root)?;
    let raw_base = reg.destination_registration.read(root)?;
    let base: DestinationRegistration =
        toml::from_str(&raw_base).map_err(|e| format!("destination registration: {e}"))?;
    let l = &base.limits;
    require(
        l.context_tokens == profile::CONTEXT
            && l.prefill_chunk_tokens == profile::CHUNK
            && l.decode_batch_cap == profile::BATCH
            && l.projected_phases_per_arrival == PROJECTED_PHASE_CAP,
        "registered phase limits differ from replay",
    )?;
    base.paper.read(root)?;
    let profile = Profile::load(&base.profile, root)?;
    Ok(Inputs { reg, base, profile })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_rounds_half_ms_earlier() {
        assert_eq!(ladder_arrival_ms(4995, 1_250_001, 3), 4994);
        assert_eq!(ladder_arrival_ms(4995, 1_250_000, 3), 4994); // 4994.500 ms
        assert_eq!(ladder_arrival_ms(4995, 1_249_999, 3), 4995);
    }

    #[test]
    fn sealed_grid_passes_without_outcomes() {
        let inputs = load().unwrap();
        let cells = inputs.witnesses().unwrap();
        assert_eq!(cells.len(), 54);
        assert_eq!(cells[0].probe_id, 6);
        assert_eq!(cells[18].probe_id, 7);
    }
}
