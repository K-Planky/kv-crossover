//! Wall-clock microbenchmark on fixed observations, not a policy replay.
use super::*;
use crate::comparison::{POLICIES, primary_scores, primary_winner};
use kv_crossover::router::{
    ActionScore, ComputeForecast, CopyMenu, DecisionForecast, PROJECTED_PHASE_CAP,
};
use serde::Serialize;
use std::{hint::black_box, time::Instant};

const REPETITIONS: usize = 7;
const REFERENCE: &str = "nominal";

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "engine", rename_all = "snake_case")]
enum Policy {
    Primary {
        name: &'static str,
    },
    Matrix {
        menu: CopyMenu,
        compute: ComputeForecast,
        link: CopyForecast,
    },
}

fn policies() -> Vec<Policy> {
    let mut policies: Vec<_> = POLICIES
        .into_iter()
        .map(|name| Policy::Primary { name })
        .collect();
    for menu in [CopyMenu::Longest, CopyMenu::Budgeted] {
        for compute in [ComputeForecast::Serial, ComputeForecast::SchedulerAware] {
            for link in [CopyForecast::Nominal, CopyForecast::ContentionAware] {
                policies.push(Policy::Matrix {
                    menu,
                    compute,
                    link,
                });
            }
        }
    }
    policies
}

#[derive(PartialEq, Eq)]
enum Scores {
    Primary(Vec<ActionScore>),
    Matrix(DecisionForecast),
}

#[derive(PartialEq, Eq)]
struct Scored {
    scores: Scores,
    winner: Option<ForecastWinner>,
}

impl Policy {
    fn score(self, view: &RouterView, profile: &Profile) -> Result<Scored, String> {
        let (scores, winner) = match self {
            Policy::Primary { name } => {
                let scores = primary_scores(name, view, profile)?;
                let winner = primary_winner(name, &scores).map(|s| ForecastWinner {
                    worker: s.placement.worker,
                    action: s.action,
                    predicted_ttft_ns: s.placement.predicted_ttft_ns,
                });
                (Scores::Primary(scores), winner)
            }
            Policy::Matrix {
                menu,
                compute,
                link,
            } => {
                let scores = view.forecast_actions(profile, menu, link, compute)?;
                let winner = scores.winner().map(|s| ForecastWinner {
                    worker: s.worker,
                    action: s.action,
                    predicted_ttft_ns: s.predicted_ttft_ns,
                });
                (Scores::Matrix(scores), winner)
            }
        };
        Ok(Scored { scores, winner })
    }
}

#[derive(Serialize)]
struct Sample {
    winner: Option<ForecastWinner>,
    candidates: usize,
    projected_phases: usize,
    fell_back_to_serial: bool,
    elapsed_ns: [u64; REPETITIONS],
}
impl Scored {
    fn sample(&self) -> Sample {
        let (candidates, projected_phases, fell_back_to_serial) = match &self.scores {
            Scores::Primary(s) => (s.len(), 0, false),
            Scores::Matrix(s) => (s.scores.len(), s.projected_phases, s.fell_back_to_serial),
        };
        Sample {
            winner: self.winner,
            candidates,
            projected_phases,
            fell_back_to_serial,
            elapsed_ns: [0; REPETITIONS],
        }
    }
}

#[derive(Serialize)]
struct Distribution {
    mean: f64,
    p95: usize,
    max: usize,
}
impl Distribution {
    fn of(values: impl Iterator<Item = usize>) -> Self {
        let mut values: Vec<_> = values.collect();
        values.sort_unstable();
        Self {
            mean: values.iter().sum::<usize>() as f64 / values.len() as f64,
            p95: p95(&values),
            max: values[values.len() - 1],
        }
    }
}

fn p95<T: Copy>(sorted: &[T]) -> T {
    sorted[sorted.len() - sorted.len() / 20 - 1]
}

#[derive(Serialize)]
struct Summary {
    median_elapsed_ns: f64,
    p95_elapsed_ns: u64,
    candidates: Distribution,
    projected_phases: Distribution,
    fallbacks: usize,
    fallback_fraction: f64,
}
impl Summary {
    fn of(samples: &[Sample]) -> Self {
        let mut times: Vec<_> = samples.iter().flat_map(|s| s.elapsed_ns).collect();
        times.sort_unstable();
        let middle = times.len() / 2;
        let fallbacks = samples.iter().filter(|s| s.fell_back_to_serial).count();
        Self {
            median_elapsed_ns: (times[(times.len() - 1) / 2] as f64 + times[middle] as f64) / 2.,
            p95_elapsed_ns: p95(&times),
            candidates: Distribution::of(samples.iter().map(|s| s.candidates)),
            projected_phases: Distribution::of(samples.iter().map(|s| s.projected_phases)),
            fallbacks,
            fallback_fraction: fallbacks as f64 / samples.len() as f64,
        }
    }
}

#[derive(Serialize)]
struct PolicyTiming {
    policy: Policy,
    summary: Summary,
    // Aligned with TraceTiming::view_keys, including no-candidate decisions.
    samples: Vec<Sample>,
}

#[derive(Serialize)]
struct TraceTiming {
    trace: &'static str,
    view_keys: Vec<(usize, u64)>, // source line ID, replay tick (ns)
    policies: Vec<PolicyTiming>,
}

#[derive(Serialize)]
struct Audit {
    registration_sha256: &'static str,
    reference_primary_policy: &'static str,
    repetitions: usize,
    projected_phase_cap: usize,
    traces: Vec<TraceTiming>,
}

fn capture_views(
    replay: Replay<'_>,
    profile: &Profile,
    blocks: &[Block],
) -> Result<Vec<(usize, RouterView)>, String> {
    let mut views = Vec::new();
    Ledger::drain(replay, |id, view| {
        let ms = view.observed_at_ns / NS_PER_MS;
        if blocks
            .iter()
            .any(|b| (b.measure_ms[0]..b.measure_ms[1]).contains(&ms))
        {
            views.push((id.0, view.clone()));
        }
        choose(REFERENCE, view, profile)
    })?;
    Ok(views)
}

fn measure(
    trace: &'static str,
    views: &[(usize, RouterView)],
    profile: &Profile,
) -> Result<TraceTiming, String> {
    if views.is_empty() {
        return Err(format!("{trace}: no measured views to benchmark"));
    }
    let policies = policies();
    let score_error = |policy, id, e| format!("{trace} request {id} {policy:?}: {e}");
    // One untimed pass warms each arm and gives every timed call an exact
    // score/winner reference, including rejected and phase-cap decisions.
    let expected = policies
        .iter()
        .map(|&policy| {
            views
                .iter()
                .map(|(id, view)| {
                    policy
                        .score(view, profile)
                        .map_err(|e| score_error(policy, id, e))
                })
                .collect::<Result<Vec<_>, String>>()
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut samples: Vec<Vec<_>> = expected
        .iter()
        .map(|pass| pass.iter().map(Scored::sample).collect())
        .collect();
    for repetition in 0..REPETITIONS {
        for (row, (id, view)) in views.iter().enumerate() {
            // Rotate who scores a view first, both across views and passes.
            for offset in 0..policies.len() {
                let arm = (row + repetition + offset) % policies.len();
                let policy = policies[arm];
                let start = Instant::now();
                let result = black_box(policy).score(black_box(view), black_box(profile));
                black_box(&result);
                let elapsed = start.elapsed();
                let scored = result.map_err(|e| score_error(policy, id, e))?;
                if scored != expected[arm][row] {
                    return Err(score_error(
                        policy,
                        id,
                        format!("scores or winner changed in repetition {}", repetition + 1),
                    ));
                }
                samples[arm][row].elapsed_ns[repetition] = u64::try_from(elapsed.as_nanos())
                    .map_err(|_| format!("{trace} request {id}: elapsed time overflow"))?;
            }
        }
    }
    Ok(TraceTiming {
        trace,
        view_keys: views
            .iter()
            .map(|(id, view)| (*id, view.observed_at_ns))
            .collect(),
        policies: policies
            .into_iter()
            .zip(samples)
            .map(|(policy, samples)| PolicyTiming {
                policy,
                summary: Summary::of(&samples),
                samples,
            })
            .collect(),
    })
}

pub fn run(path: &Path) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("bench-scoring requires a release build (cargo run --release --locked)".into());
    }
    let (protocol, c, dir) = load_frozen(path)?;
    let profile = Profile::load(&c.vidur_a100, &dir)?;
    let blocks = blocks(&protocol);
    let mut traces = Vec::new();
    for (trace, file) in [
        ("conversation", &c.mooncake.conversation),
        ("toolagent", &c.mooncake.toolagent),
    ] {
        let replay = Replay::at_times(
            continuous_feed(load_source(file, &dir, protocol.end_ms)?)?,
            c.protocol.link_bytes_per_second,
            &profile,
            c.workers.kv_bytes_each,
        )?;
        let views =
            capture_views(replay, &profile, &blocks).map_err(|e| format!("{trace}: {e}"))?;
        traces.push(measure(trace, &views, &profile)?);
    }
    let audit = Audit {
        registration_sha256: REGISTRATION_SHA256,
        reference_primary_policy: REFERENCE,
        repetitions: REPETITIONS,
        projected_phase_cap: PROJECTED_PHASE_CAP,
        traces,
    };
    let mut bytes = serde_json::to_vec(&audit).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| format!("writing scoring benchmark: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_keeps_unmeasured_history_and_tied_arrival_order() {
        use kv_crossover::{TraceRequest, workload::RequestId};

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("experiments/followup-v1.toml");
        let (_, c, dir) = load_frozen(&path).unwrap();
        let profile = Profile::load(&c.vidur_a100, &dir).unwrap();
        let arrivals = [(1, 0), (2, 1_000), (3, 1_000), (4, 2_000)].map(|(id, ms)| {
            let request = TraceRequest::parse_line(&format!(
                r#"{{"timestamp":{ms},"input_length":1025,"output_length":1,"hash_ids":[1,2,3]}}"#
            ))
            .unwrap();
            (
                ms * NS_PER_MS,
                Arrival {
                    id: RequestId(id),
                    request,
                },
            )
        });
        let replay = Replay::at_times(
            arrivals.into(),
            c.protocol.link_bytes_per_second,
            &profile,
            c.workers.kv_bytes_each,
        )
        .unwrap();
        let views = capture_views(
            replay,
            &profile,
            &[Block {
                reset_ms: 0,
                measure_ms: [1_000, 2_000],
                feed_end_ms: 3_000,
            }],
        )
        .unwrap();
        assert_eq!(views.len(), 2);
        let [(id2, view2), (id3, view3)] = views.as_slice() else {
            unreachable!()
        };
        assert_eq!((*id2, *id3), (2, 3));
        assert_eq!(view2.workers[0].cached_tokens, 1024);
        assert!(view2.workers[0].schedule.prefill.is_empty());
        assert_eq!(view3.workers[0].schedule.prefill[0].id, RequestId(2));

        let timing = measure("fixture", &views, &profile).unwrap();
        for arm in timing.policies {
            let (candidates, scheduler) = match arm.policy {
                Policy::Primary {
                    name: "shortest" | "local",
                } => (2, false),
                Policy::Primary { .. } => (3, false),
                Policy::Matrix { menu, compute, .. } => (
                    if menu == CopyMenu::Budgeted { 4 } else { 3 },
                    compute == ComputeForecast::SchedulerAware,
                ),
            };
            assert_eq!(arm.samples.len(), 2);
            assert_eq!(arm.samples[0].winner.unwrap().worker, WorkerId::A);
            for row in arm.samples {
                assert_eq!(row.candidates, candidates);
                assert_eq!(row.projected_phases > 0, scheduler);
                assert!(!row.fell_back_to_serial);
            }
        }
    }

    #[test]
    fn summary_pools_calls_but_counts_work_and_fallback_per_view() {
        let samples = [
            Sample {
                winner: None,
                candidates: 0,
                projected_phases: 0,
                fell_back_to_serial: false,
                elapsed_ns: [1, 3, 5, 7, 9, 11, 13],
            },
            Sample {
                winner: None,
                candidates: 6,
                projected_phases: PROJECTED_PHASE_CAP,
                fell_back_to_serial: true,
                elapsed_ns: [2, 4, 6, 8, 10, 12, 1000],
            },
        ];
        let s = Summary::of(&samples);
        assert_eq!((s.median_elapsed_ns, s.p95_elapsed_ns), (7.5, 1000));
        assert_eq!((s.candidates.mean, s.candidates.p95), (3., 6));
        assert_eq!(s.projected_phases.max, PROJECTED_PHASE_CAP);
        assert_eq!((s.fallbacks, s.fallback_fraction), (1, 0.5));
        assert_eq!(p95(&(1..=20).collect::<Vec<_>>()), 19);
    }
}
