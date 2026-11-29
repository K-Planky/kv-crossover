//! Force one placement at a time on the declared reset sample, not a new policy replay.
use super::{
    super::inspect::{Evaluation, Experiment, Placement, Run, decoding_neighbors, placement},
    *,
};
use kv_crossover::{
    BLOCK_TOKENS,
    router::{ActionScore, ComputeForecast, CopyMenu, PROJECTED_PHASE_CAP},
    workload::RequestId,
};
use serde::Serialize;
use std::collections::BTreeSet;

// These values are pinned by load_frozen's digest of [intervention] in v1.
const RESET_BLOCKS: [usize; 3] = [1, 11, 21];
const MIN_PLACEMENTS: usize = 2;
const MAX_PLACEMENTS: usize = 32;

type Ids = BTreeSet<usize>;

#[derive(Serialize)]
struct Audit {
    schema: &'static str,
    registration_sha256: &'static str,
    ttft_target_ns: u64,
    tpot_target_ns: u64,
    projected_phase_cap: usize,
    samples: Vec<Sample>,
}

#[derive(Serialize)]
struct Sample {
    trace: &'static str,
    reset_block: usize,
    bounds: Block,
    measured_offered: usize,
    // Measured arrivals in replay order through the first eligible one, or all
    // measured arrivals if none qualified. Count physical placements, not policies.
    scanned_id_and_placement_count: Vec<(usize, usize)>,
    case: Option<Case>,
}

#[derive(Serialize)]
struct Case {
    request_id: usize,
    source_arrival_ms: u64,
    replay_arrival_ns: u64,
    input_tokens: usize,
    local_prefix_blocks_a_b: [usize; 2],
    candidates: Vec<ActionScore>, // Stable candidate indices; nominal/serial on the budgeted menu.
    reference_candidate_index: Option<usize>,
    forced_reference_matches: Option<bool>,
    reference: Evaluation,
    reference_regret_ns: Option<u64>,
    active_at_decision_ids: Ids,
    reference_active_on_time_ids: Ids,
    reference_measured_other_on_time_ids: Ids,
    branches: Vec<Branch>,
    rankings: Vec<Ranking>,
    first_tokens: FirstTokens,
}

#[derive(Serialize)]
struct Branch {
    candidate_index: usize,
    evaluation: Evaluation,
    regret_ns: Option<u64>,
    measured_other_on_time: OnTimeDelta,
    active_on_time: OnTimeDelta,
}

#[derive(Serialize)]
struct OnTimeDelta {
    gained_ids: Vec<usize>,
    lost_ids: Vec<usize>,
    net: i64,
}

impl OnTimeDelta {
    fn from_ids(reference: &Ids, alternative: &Ids) -> Self {
        Self {
            gained_ids: alternative.difference(reference).copied().collect(),
            lost_ids: reference.difference(alternative).copied().collect(),
            net: alternative.len() as i64 - reference.len() as i64,
        }
    }
}

#[derive(Serialize)]
struct Ranking {
    menu: CopyMenu,
    compute: ComputeForecast,
    link: CopyForecast,
    fell_back_to_serial: bool,
    projected_phases: usize,
    // Production tie-break order; equal times are still latency ties.
    best_first: Vec<RankedCandidate>,
    chosen_regret_ns: Option<u64>,
}

#[derive(Serialize)]
struct RankedCandidate {
    candidate_index: usize,
    predicted_ttft_ns: u64,
    predicted_blocks_ready_ns: u64,
}

#[derive(Serialize)]
struct FirstTokens {
    fastest_ttft_ns: Option<u64>,
    fastest_candidate_indices: Vec<usize>,
    no_token_candidate_indices: Vec<usize>,
    all_failed_to_emit: bool,
}

impl FirstTokens {
    fn compare(times: &[Option<u64>]) -> Self {
        let fastest_ttft_ns = times.iter().copied().flatten().min();
        Self {
            fastest_ttft_ns,
            fastest_candidate_indices: times
                .iter()
                .enumerate()
                .filter(|&(_, &t)| t.is_some() && t == fastest_ttft_ns)
                .map(|(i, _)| i)
                .collect(),
            no_token_candidate_indices: times
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.is_none().then_some(i))
                .collect(),
            all_failed_to_emit: !times.is_empty() && fastest_ttft_ns.is_none(),
        }
    }

    fn regret(&self, ttft_ns: Option<u64>) -> Option<u64> {
        Some(ttft_ns? - self.fastest_ttft_ns?)
    }
}

fn placement_count(view: &RouterView) -> usize {
    view.workers
        .iter()
        .map(|w| usize::from(w.can_admit_local) + w.copy_plans(CopyMenu::Budgeted).len())
        .sum()
}

fn sample(
    exp: &Experiment<'_>,
    trace: &'static str,
    reset_block: usize,
    bounds: Block,
) -> Result<Sample, String> {
    let measured_offered = exp
        .window
        .arrivals
        .iter()
        .filter(|(ns, _)| exp.window.measured_ns.contains(ns))
        .count();
    let mut scanned = Vec::new();
    let base = exp.replay(
        |id, view| {
            if !exp.window.measured_ns.contains(&view.observed_at_ns) {
                return false;
            }
            let count = placement_count(view);
            scanned.push((id.0, count));
            count >= MIN_PLACEMENTS
        },
        None,
    )?;
    let case = base
        .map(|base| branches(exp, bounds.reset_ms, base))
        .transpose()?;
    Ok(Sample {
        trace,
        reset_block,
        bounds,
        measured_offered,
        scanned_id_and_placement_count: scanned,
        case,
    })
}

fn branches(exp: &Experiment<'_>, reset_ms: u64, base: Run) -> Result<Case, String> {
    let view = &base.decision.view;
    let candidates = &base.decision.nominal;
    let candidate_index = |target: Placement| {
        candidates
            .iter()
            .position(|s| placement(s) == target)
            .ok_or_else(|| format!("placement {target:?} missing from feasible menu"))
    };
    if candidates.len() != placement_count(view)
        || !(MIN_PLACEMENTS..=MAX_PLACEMENTS).contains(&candidates.len())
    {
        return Err("selected view disagrees with registered placement bounds".into());
    }
    let reference_candidate_index = base.decision.reference.map(candidate_index).transpose()?;
    let active_at_decision_ids: Ids = view
        .workers
        .iter()
        .flat_map(|w| {
            let s = &w.schedule;
            s.prefill
                .iter()
                .chain(&s.decode)
                .chain(s.pending.iter().map(|p| &p.job))
                .map(|j| j.id.0)
        })
        .collect();
    let active_on_time = |l: &Ledger| -> Result<Ids, String> {
        let [ttft, tpot] = exp.targets_ns;
        let mut ids = Ids::new();
        for &id in &active_at_decision_ids {
            let outcome = l
                .outcome(RequestId(id))
                .ok_or_else(|| format!("no outcome for active request {id}"))?;
            if outcome.on_time(ttft, tpot) {
                ids.insert(id);
            }
        }
        Ok(ids)
    };
    let measured_other_on_time = |l: &Ledger| {
        let mut ids = exp.on_time_ids(l);
        ids.remove(&base.id.0);
        ids
    };
    let reference_active_on_time_ids = active_on_time(&base.ledger)?;
    let reference_measured_other_on_time_ids = measured_other_on_time(&base.ledger);
    let neighbors = decoding_neighbors(&base);
    let reference = exp.evaluate(&base, &neighbors);
    let mut branches = Vec::new();
    for (i, candidate) in candidates.iter().enumerate() {
        let run = exp.force(&base, placement(candidate))?;
        branches.push(Branch {
            candidate_index: i,
            evaluation: exp.evaluate(&run, &neighbors),
            regret_ns: None,
            measured_other_on_time: OnTimeDelta::from_ids(
                &reference_measured_other_on_time_ids,
                &measured_other_on_time(&run.ledger),
            ),
            active_on_time: OnTimeDelta::from_ids(
                &reference_active_on_time_ids,
                &active_on_time(&run.ledger)?,
            ),
        });
    }
    let times: Vec<_> = branches
        .iter()
        .map(|b| b.evaluation.observed_ttft_ns)
        .collect();
    let first_tokens = FirstTokens::compare(&times);
    for branch in &mut branches {
        branch.regret_ns = first_tokens.regret(branch.evaluation.observed_ttft_ns);
    }
    let mut rankings = Vec::new();
    for menu in [CopyMenu::Longest, CopyMenu::Budgeted] {
        for compute in [ComputeForecast::Serial, ComputeForecast::SchedulerAware] {
            for link in [CopyForecast::Nominal, CopyForecast::ContentionAware] {
                // Forecast on the reference snapshot only. Run each menu separately:
                // one arm's cap exhaustion must not change another arm's scores.
                let forecasts = view.forecast_actions(exp.profile, menu, link, compute)?;
                let fell_back_to_serial = forecasts.fell_back_to_serial;
                let projected_phases = forecasts.projected_phases;
                let best_first = forecasts
                    .into_ranked()
                    .into_iter()
                    .map(|s| {
                        Ok(RankedCandidate {
                            candidate_index: candidate_index((s.worker, s.action))?,
                            predicted_ttft_ns: s.predicted_ttft_ns,
                            predicted_blocks_ready_ns: s.predicted_blocks_ready_ns,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let winner = best_first.first().map(|s| s.candidate_index);
                if (menu, compute, link)
                    == (
                        CopyMenu::Longest,
                        ComputeForecast::Serial,
                        CopyForecast::Nominal,
                    )
                    && winner != reference_candidate_index
                {
                    return Err("reference ranking disagrees with executed placement".into());
                }
                rankings.push(Ranking {
                    menu,
                    compute,
                    link,
                    fell_back_to_serial,
                    projected_phases,
                    best_first,
                    chosen_regret_ns: winner.and_then(|i| branches[i].regret_ns),
                });
            }
        }
    }
    Ok(Case {
        request_id: base.id.0,
        source_arrival_ms: reset_ms + view.observed_at_ns / NS_PER_MS,
        replay_arrival_ns: view.observed_at_ns,
        input_tokens: view.input_tokens,
        local_prefix_blocks_a_b: view
            .workers
            .each_ref()
            .map(|w| w.cached_tokens / BLOCK_TOKENS),
        candidates: base.decision.nominal,
        reference_candidate_index,
        forced_reference_matches: reference_candidate_index.map(|_| true),
        reference_regret_ns: first_tokens.regret(reference.observed_ttft_ns),
        reference,
        active_at_decision_ids,
        reference_active_on_time_ids,
        reference_measured_other_on_time_ids,
        branches,
        rankings,
        first_tokens,
    })
}

pub fn run(path: &Path) -> Result<(), String> {
    let (protocol, c, dir) = load_frozen(path)?;
    let profile = Profile::load(&c.vidur_a100, &dir)?;
    let targets_ns = [
        ticks(c.protocol.ttft_ms, NS_PER_MS)?,
        ticks(c.protocol.tpot_ms, NS_PER_MS)?,
    ];
    let mut samples = Vec::new();
    for (trace, file) in [
        ("conversation", &c.mooncake.conversation),
        ("toolagent", &c.mooncake.toolagent),
    ] {
        let rows = load_source(file, &dir, protocol.end_ms)?;
        for (i, bounds) in blocks(&protocol).into_iter().enumerate() {
            let reset_block = i + 1;
            if !RESET_BLOCKS.contains(&reset_block) {
                continue;
            }
            let exp = Experiment {
                window: reset_window(&c.protocol, bounds.measure_ms, NS_PER_MS, &rows)?,
                profile: &profile,
                rate: c.protocol.link_bytes_per_second,
                kv_bytes: c.workers.kv_bytes_each,
                policy: "nominal",
                targets_ns,
            };
            samples.push(
                sample(&exp, trace, reset_block, bounds)
                    .map_err(|e| format!("{trace} reset block {reset_block}: {e}"))?,
            );
        }
    }
    let audit = Audit {
        schema: "kv-crossover/placement-regret-v1",
        registration_sha256: REGISTRATION_SHA256,
        ttft_target_ns: targets_ns[0],
        tpot_target_ns: targets_ns[1],
        projected_phase_cap: PROJECTED_PHASE_CAP,
        samples,
    };
    // Do not emit a successful-looking partial audit if a case fails.
    let mut bytes = serde_json::to_vec_pretty(&audit).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| format!("writing placement regret: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kv_crossover::{TraceRequest, kv::BYTES_PER_TOKEN};

    #[test]
    fn selection_skips_an_ineligible_measured_arrival_and_forces_interior_cuts() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("experiments/followup-v1.toml");
        let (_, c, dir) = load_frozen(&path).unwrap();
        let profile = Profile::load(&c.vidur_a100, &dir).unwrap();
        let at = |id, ms, input_length: usize| {
            let hashes: Vec<_> = (1..=input_length.div_ceil(BLOCK_TOKENS)).collect();
            let request = TraceRequest::parse_line(&serde_json::json!({
                "timestamp": ms, "input_length": input_length, "output_length": 1, "hash_ids": hashes,
            }).to_string()).unwrap();
            (
                ms * NS_PER_MS,
                Arrival {
                    id: RequestId(id),
                    request,
                },
            )
        };
        let mut exp = Experiment {
            window: ResetWindow {
                measured_ns: 3_000 * NS_PER_MS..4_000 * NS_PER_MS,
                arrivals: vec![
                    at(1, 0, 1025),
                    at(2, 3000, 2050),
                    at(3, 3000, 1025),
                    at(4, 3000, 1025),
                ],
            },
            profile: &profile,
            rate: c.protocol.link_bytes_per_second,
            kv_bytes: 2048 * BYTES_PER_TOKEN,
            policy: "nominal",
            targets_ns: [NS_PER_MS * 1000, NS_PER_MS * 100],
        };
        let bounds = || Block {
            reset_ms: 0,
            measure_ms: [3000, 4000],
            feed_end_ms: 5000,
        };
        let selected = sample(&exp, "fixture", 1, bounds()).unwrap();
        assert_eq!(selected.measured_offered, 3);
        assert_eq!(selected.scanned_id_and_placement_count, [(2, 0), (3, 4)]);
        let case = selected.case.unwrap();
        assert_eq!(case.request_id, 3);
        assert_eq!(case.forced_reference_matches, Some(true));
        assert_eq!(case.branches.len(), 4);
        assert_eq!(
            placement(&case.candidates[2]),
            (WorkerId::B, Action::Transfer { prefix_blocks: 1 })
        );
        assert_eq!(
            case.branches[2].evaluation.run_delivered_bytes,
            u128::from(512 * BYTES_PER_TOKEN)
        );
        assert!(
            case.rankings
                .iter()
                .all(|r| r.best_first.len() == if r.menu == CopyMenu::Longest { 3 } else { 4 })
        );

        exp.window.arrivals.truncate(2);
        let empty = sample(&exp, "fixture", 1, bounds()).unwrap();
        assert_eq!(empty.measured_offered, 1);
        assert_eq!(empty.scanned_id_and_placement_count, [(2, 0)]);
        assert!(empty.case.is_none());
    }

    #[test]
    fn regret_compares_token_times_not_success_targets_and_never_invents_missing_ttft() {
        let times = [Some(20), None, Some(10), Some(10)];
        let first = FirstTokens::compare(&times);
        assert_eq!(first.fastest_candidate_indices, [2, 3]);
        assert_eq!(first.no_token_candidate_indices, [1]);
        assert_eq!(
            times.map(|t| first.regret(t)),
            [Some(10), None, Some(0), Some(0)]
        );
        assert!(!first.all_failed_to_emit);

        let failed = FirstTokens::compare(&[None, None]);
        assert!(failed.all_failed_to_emit);
        assert!(failed.fastest_candidate_indices.is_empty());
        assert_eq!(failed.no_token_candidate_indices, [0, 1]);
        assert_eq!(failed.regret(None), None);
        assert!(!FirstTokens::compare(&[]).all_failed_to_emit);
    }
}
