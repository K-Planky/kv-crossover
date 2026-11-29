//! Rerun an original reset window, changing at most one placement.
use super::*;
use kv_crossover::{
    BLOCK_TOKENS,
    ledger::Outcome,
    replay::{Event, Phase},
    router::{ActionScore, CopyMenu},
    workload::RequestId,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write as _,
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    config: PathBuf,
    #[arg(long, value_parser = ["conversation", "toolagent"])]
    trace: String,
    /// Start of a configured measurement window in source milliseconds.
    #[arg(long)]
    window_start_ms: u64,
    #[arg(long)]
    load: f64,
    /// Unmodified policy before and after the intervention.
    #[arg(long, value_parser = POLICIES)]
    policy: String,
    #[arg(long)]
    request_id: usize,
    /// Report one alternative instead of the entire feasible menu.
    #[arg(long, requires = "force_cut", value_parser = ["A", "B"])]
    force_worker: Option<String>,
    /// Total usable prefix on that worker (blocks), including local reuse.
    #[arg(long, requires = "force_worker")]
    force_cut: Option<usize>,
}

pub(super) type Placement = (WorkerId, Action);
type TimedEvent = (u64, Event);

pub(super) fn placement(score: &ActionScore) -> Placement {
    (score.placement.worker, score.action)
}

#[derive(PartialEq, Eq)]
pub(super) struct Decision {
    pub(super) view: RouterView,
    pub(super) nominal: Vec<ActionScore>,
    aware: Vec<ActionScore>,
    pub(super) reference: Option<Placement>,
}

pub(super) struct Run {
    pub(super) id: RequestId,
    pub(super) ledger: Ledger,
    pub(super) decision: Decision,
    // Includes the focal Arrival event, but no effect of its placement.
    history: Vec<TimedEvent>,
    after: Vec<TimedEvent>,
}

pub(super) struct Experiment<'a> {
    pub(super) window: ResetWindow,
    pub(super) profile: &'a Profile,
    pub(super) rate: NonZeroU64,
    pub(super) kv_bytes: u64,
    pub(super) policy: &'a str,
    pub(super) targets_ns: [u64; 2],
}

impl Experiment<'_> {
    /// Select at most one arrival from the same fresh views as the reference policy.
    pub(super) fn replay(
        &self,
        mut select: impl FnMut(RequestId, &RouterView) -> bool,
        force: Option<Placement>,
    ) -> Result<Option<Run>, String> {
        let replay = Replay::at_times(
            self.window.arrivals.clone(),
            self.rate,
            self.profile,
            self.kv_bytes,
        )?;
        let mut selected = None;
        let mut events = Vec::new();
        // Fresh view only. The legacy menu still defines ledger diagnostics and
        // continuation; a forced cut is validated against Budgeted at this arrival only.
        let ledger = Ledger::drain_observed(
            replay,
            |id, view| {
                let reference = choose(self.policy, view, self.profile)?;
                if selected.is_some() || !select(id, view) {
                    return Ok(reference);
                }
                let score = |forecast| {
                    view.action_scores_with_menu(self.profile, CopyMenu::Budgeted, Some(forecast))
                };
                let nominal = score(CopyForecast::Nominal)?;
                let aware = score(CopyForecast::ContentionAware)?;
                if let Some(forced) = force
                    && !nominal.iter().any(|s| placement(s) == forced)
                {
                    return Err(format!("infeasible forced placement {forced:?}"));
                }
                selected = Some((
                    id,
                    Decision {
                        view: view.clone(),
                        nominal,
                        aware,
                        reference,
                    },
                ));
                Ok(force.or(reference))
            },
            |now, event| events.push((now, event.clone())),
        )?;
        let Some((id, decision)) = selected else {
            return Ok(None);
        };
        let arrival_event = events
            .iter()
            .position(|(_, event)| *event == Event::Arrival(id))
            .expect("observer sees every routed arrival");
        let after = events.split_off(arrival_event + 1);
        Ok(Some(Run {
            id,
            ledger,
            decision,
            history: events,
            after,
        }))
    }

    pub(super) fn force(&self, base: &Run, forced: Placement) -> Result<Run, String> {
        let run = self
            .replay(|id, _| id == base.id, Some(forced))?
            .ok_or_else(|| format!("request {} was not replayed", base.id.0))?;
        if run.history != base.history || run.decision != base.decision {
            return Err(format!(
                "{forced:?}: pre-decision events or observation differ"
            ));
        }
        let at = base.history.last().unwrap().0;
        let difference = base.ledger.first_placement_difference(&run.ledger)?;
        if base.decision.reference == Some(forced) {
            if run.ledger != base.ledger || run.after != base.after {
                return Err(format!(
                    "{forced:?}: forcing the reference changed the replay"
                ));
            }
        } else if difference != Some((at, base.id)) {
            return Err(format!(
                "{forced:?}: first placement difference is {difference:?}"
            ));
        }
        Ok(run)
    }

    pub(super) fn on_time_ids(&self, ledger: &Ledger) -> BTreeSet<usize> {
        let [ttft, tpot] = self.targets_ns;
        ledger
            .measured_outcomes(self.window.measured_ns.clone())
            .filter_map(|(id, r)| r.on_time(ttft, tpot).then_some(id.0))
            .collect()
    }

    pub(super) fn evaluate(&self, run: &Run, neighbors: &BTreeMap<usize, u64>) -> Evaluation {
        let mut tokens: BTreeMap<_, _> =
            neighbors.iter().map(|(&id, &ns)| (id, vec![ns])).collect();
        let mut receipts = BTreeMap::new();
        for (ns, event) in &run.after {
            match event {
                Event::WorkDone(_, Phase::Decode(ids)) => {
                    for id in ids {
                        if let Some(times) = tokens.get_mut(&id.0) {
                            times.push(*ns);
                        }
                    }
                }
                Event::BlockReceived(worker, _) => {
                    *receipts.entry((*ns, *worker)).or_insert(0) += 1
                }
                _ => (),
            }
        }
        let r = run.ledger.outcome(run.id).unwrap();
        let [ttft, tpot] = self.targets_ns;
        Evaluation {
            observed_ttft_ns: r.ttft_ns(),
            on_time: r.on_time(ttft, tpot),
            outcome: r.clone(),
            run_delivered_bytes: run.ledger.delivered_bytes(),
            neighbor_token_times_ns: tokens,
            receipts_after_arrival: receipts
                .into_iter()
                .map(|((time_ns, worker), blocks)| Receipt {
                    time_ns,
                    worker,
                    blocks,
                })
                .collect(),
        }
    }
}

// Identify neighbors for evaluation only. They emitted before the decision
// and were not already done: on the reference continuation at least one later
// token or capacity failure belongs to them. Keep their last pre-decision token.
pub(super) fn decoding_neighbors(base: &Run) -> BTreeMap<usize, u64> {
    let mut later = BTreeSet::new();
    for (_, event) in &base.after {
        match event {
            Event::WorkDone(_, Phase::Decode(ids)) => later.extend(ids.iter().map(|id| id.0)),
            Event::DecodeCapacityFailure(_, id) => {
                later.insert(id.0);
            }
            _ => (),
        }
    }
    let mut neighbors = BTreeMap::new();
    for (ns, event) in &base.history {
        if let Event::WorkDone(_, Phase::Decode(ids)) = event {
            for id in ids.iter().filter(|id| later.contains(&id.0)) {
                neighbors.insert(id.0, *ns);
            }
        }
    }
    neighbors
}

#[derive(Serialize)]
struct Candidate<'a> {
    nominal: &'a ActionScore,
    aware: &'a ActionScore,
    in_longest_menu: bool,
}

#[derive(Serialize)]
pub(super) struct Evaluation {
    outcome: Outcome,
    pub(super) observed_ttft_ns: Option<u64>,
    on_time: bool,
    pub(super) run_delivered_bytes: u128,
    neighbor_token_times_ns: BTreeMap<usize, Vec<u64>>,
    receipts_after_arrival: Vec<Receipt>,
}

#[derive(Serialize)]
struct Receipt {
    time_ns: u64,
    worker: WorkerId,
    blocks: usize,
}

#[derive(Serialize)]
struct Branch {
    candidate_index: usize,
    #[serde(flatten)]
    evaluation: Evaluation,
    on_time_count: usize,
    gained_on_time_ids: Vec<usize>,
    lost_on_time_ids: Vec<usize>,
}

fn inspect(args: &Args) -> Result<serde_json::Value, String> {
    let input =
        fs::read_to_string(&args.config).map_err(|e| format!("{}: {e}", args.config.display()))?;
    let config: Config =
        toml::from_str(&input).map_err(|e| format!("{}: {e}", args.config.display()))?;
    validate_protocol(&config)?;
    let p = &config.protocol;
    let bounds = p
        .measurement_windows_ms
        .iter()
        .copied()
        .find(|b| b[0] == args.window_start_ms)
        .ok_or_else(|| {
            format!(
                "unconfigured measurement window start {} ms",
                args.window_start_ms
            )
        })?;
    if !p.offered_load_multipliers.contains(&args.load) {
        return Err(format!("unconfigured offered load {}", args.load));
    }
    let dir = args.config.parent().unwrap_or(Path::new("."));
    let trace = match args.trace.as_str() {
        "conversation" => &config.mooncake.conversation,
        "toolagent" => &config.mooncake.toolagent,
        _ => unreachable!(),
    };
    let rows = trace.load_arrivals(dir)?;
    let id = RequestId(args.request_id);
    let arrival =
        id.0.checked_sub(1)
            .and_then(|i| rows.get(i))
            .ok_or_else(|| format!("request {} is not a source line in {}", id.0, args.trace))?;
    let source_ms = arrival.request.arrival_ms;
    if !(bounds[0]..bounds[1]).contains(&source_ms) {
        return Err(format!(
            "request {} at {source_ms} ms is outside measurement [{}, {}) ms",
            id.0, bounds[0], bounds[1]
        ));
    }
    if !profile::supported(&arrival.request) {
        return Err(format!("request {} is outside the qualified subset", id.0));
    }
    let profile = Profile::load(&config.vidur_a100, dir)?;
    let factor = scale(args.load)?;
    let exp = Experiment {
        window: reset_window(p, bounds, factor, &rows)?,
        profile: &profile,
        rate: p.link_bytes_per_second,
        kv_bytes: config.workers.kv_bytes_each,
        policy: &args.policy,
        targets_ns: [ticks(p.ttft_ms, 1_000_000)?, ticks(p.tpot_ms, 1_000_000)?],
    };
    let base = exp
        .replay(|request, _| request == id, None)?
        .ok_or_else(|| format!("request {} was not replayed", id.0))?;
    let d = &base.decision;
    let reference_index = d
        .reference
        .map(|reference| {
            d.nominal
                .iter()
                .position(|s| placement(s) == reference)
                .ok_or_else(|| format!("request {}: reference placement is not feasible", id.0))
        })
        .transpose()?;
    let selection = if let Some(cut) = args.force_cut {
        let worker = match args.force_worker.as_deref() {
            Some("A") => WorkerId::A,
            Some("B") => WorkerId::B,
            _ => unreachable!(),
        };
        let i = d
            .nominal
            .iter()
            .position(|s| s.placement.worker == worker && s.total_prefix_blocks == cut)
            .ok_or_else(|| {
                format!(
                    "request {}: infeasible forced placement on {worker:?} at cut {cut}",
                    id.0
                )
            })?;
        i..i + 1
    } else {
        0..d.nominal.len()
    };

    let neighbors = decoding_neighbors(&base);
    let baseline_ids = exp.on_time_ids(&base.ledger);
    let baseline = exp.evaluate(&base, &neighbors);
    let mut branches = Vec::new();
    // Always force the policy's own accepted choice as a negative control,
    // even when --force-* asks to report only another branch.
    if let Some(i) = reference_index.filter(|i| !selection.contains(i)) {
        exp.force(&base, placement(&d.nominal[i]))?;
    }
    for i in selection {
        let run = exp.force(&base, placement(&d.nominal[i]))?;
        let ids = exp.on_time_ids(&run.ledger);
        branches.push(Branch {
            candidate_index: i,
            evaluation: exp.evaluate(&run, &neighbors),
            on_time_count: ids.len(),
            gained_on_time_ids: ids.difference(&baseline_ids).copied().collect(),
            lost_on_time_ids: baseline_ids.difference(&ids).copied().collect(),
        });
    }
    let min = branches
        .iter()
        .filter_map(|b| b.evaluation.observed_ttft_ns)
        .min();
    let fastest: Vec<_> = branches
        .iter()
        .filter(|b| min.is_some() && b.evaluation.observed_ttft_ns == min)
        .map(|b| b.candidate_index)
        .collect();
    let candidates: Vec<_> = d
        .nominal
        .iter()
        .zip(&d.aware)
        .map(|(nominal, aware)| {
            let in_longest_menu = match nominal.action {
                Action::Transfer { prefix_blocks } => d.view.workers
                    [nominal.placement.worker as usize]
                    .copy_plans(CopyMenu::Longest)
                    .iter()
                    .any(|p| p.prefix_blocks == prefix_blocks),
                _ => true,
            };
            Candidate {
                nominal,
                aware,
                in_longest_menu,
            }
        })
        .collect();
    let active_batches: Vec<_> = d
        .view
        .transfers
        .iter()
        .map(|t| {
            serde_json::json!({
                "destination": t.destination,
                "blocks": t.blocks.len(),
                "remaining_bytes": t.remaining_bytes,
            })
        })
        .collect();

    let config_sha256: String = Sha256::digest(input.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(serde_json::json!({
        "schema": "kv-crossover/inspect-v1",
        "trace": args.trace,
        "config_sha256": config_sha256,
        "load": args.load,
        "policy": args.policy,
        "request_id": id.0,
        "source_arrival_ms": source_ms,
        "source_measurement_ms": bounds,
        "source_replay_interval_ms": [bounds[0] - p.warmup_ms, bounds[1] + p.followup_ms],
        "replay_arrival_ns": base.history.last().unwrap().0,
        "replay_measurement_ns": [exp.window.measured_ns.start, exp.window.measured_ns.end],
        "targets_ns": {"ttft": exp.targets_ns[0], "tpot": exp.targets_ns[1]},
        "block_tokens": BLOCK_TOKENS,
        "bytes_per_block": BLOCK_TOKENS as u64 * kv_crossover::kv::BYTES_PER_TOKEN,
        "input_tokens": d.view.input_tokens,
        "local_prefix_tokens": {"A": d.view.workers[0].cached_tokens, "B": d.view.workers[1].cached_tokens},
        "active_batches": active_batches,
        "common_history_events_through_arrival": base.history.len(),
        "candidates": candidates,
        "reference_candidate_index": reference_index,
        "forced_reference_matches": reference_index.map(|_| true),
        "measured_offered": base.ledger.measured_outcomes(exp.window.measured_ns.clone()).count(),
        "reference_on_time_count": baseline_ids.len(),
        "reference": baseline,
        "branches": branches,
        "minimum_observed_ttft_ns": min,
        "fastest_candidate_indices": fastest,
    }))
}

pub fn run(args: Args) -> Result<(), String> {
    let output = inspect(&args)?;
    let mut stdout = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &output)
        .map_err(|e| format!("writing branch data: {e}"))?;
    writeln!(stdout).map_err(|e| format!("writing branch data: {e}"))
}
