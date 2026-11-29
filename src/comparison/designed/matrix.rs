//! The registered 2×2×2 policy grid. Only the chooser changes between policies.
use super::*;
use kv_crossover::{
    BLOCK_TOKENS,
    kv::BYTES_PER_TOKEN,
    ledger::Outcome,
    router::{ComputeForecast, PROJECTED_PHASE_CAP, PlacementForecast},
};

const MENUS: [CopyMenu; 2] = [CopyMenu::Longest, CopyMenu::Budgeted];
const COMPUTE: [ComputeForecast; 2] = [ComputeForecast::Serial, ComputeForecast::SchedulerAware];
const LINK: [CopyForecast; 2] = [CopyForecast::Nominal, CopyForecast::ContentionAware];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Factors {
    menus: [CopyMenu; 2],
    compute: [ComputeForecast; 2],
    link: [CopyForecast; 2],
    projected_phases_per_arrival: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Policy {
    menu: CopyMenu,
    compute: ComputeForecast,
    link: CopyForecast,
}

#[derive(Serialize)]
struct Matrix {
    registration_sha256: String,
    measurement_ns: Range<u64>,
    ttft_target_ns: u64,
    tpot_target_ns: u64,
    runs: Vec<Case>,
}

#[derive(Serialize)]
struct Case {
    seed: u64,
    link_bytes_per_second: u64,
    traffic: Traffic,
    policy: Policy,
    initial_state_sha256: String,
    injected_delivered_bytes: u128,
    routed_delivered_bytes: u128,
    receipts: Vec<(u64, WorkerId, Vec<u64>)>,
    neighbor_token_ns: Vec<u64>,
    ledger: Vec<(usize, Outcome)>,
    decisions: Vec<Decision>,
    forecasts: Vec<Forecast>,
}

#[derive(Serialize)]
struct Forecast {
    request_id: usize,
    winner: Option<PlacementForecast>,
    // Indexed by destination A/B; includes feasible remote cuts outside the policy menu.
    feasible_remote_cuts: [Vec<usize>; 2],
    candidate_count: usize,
    projected_phases: usize,
    fell_back_to_serial: bool,
}

pub fn run(path: &Path) -> Result<(), String> {
    let (reg, config, profile, registration_sha256) = load(path)?;
    if !reg.matrix.is_some_and(|f| {
        (f.menus, f.compute, f.link, f.projected_phases_per_arrival)
            == (MENUS, COMPUTE, LINK, PROJECTED_PHASE_CAP)
    }) {
        return Err(format!(
            "{}: matrix differs from the frozen v1 registration",
            path.display()
        ));
    }
    let mut runs = Vec::new();
    for seed in reg.designed.seeds {
        let workload = Workload::new(seed)?;
        for bytes_per_second in reg.designed.link_bytes_per_second {
            let rate = NonZeroU64::new(bytes_per_second).ok_or("designed: zero link rate")?;
            for traffic in reg.designed.traffic {
                for menu in MENUS {
                    for compute in COMPUTE {
                        for link in LINK {
                            let policy = Policy {
                                menu,
                                compute,
                                link,
                            };
                            let result = run_case(
                                &profile,
                                config.workers.kv_bytes_each,
                                &workload,
                                seed,
                                Cell { rate, traffic },
                                policy,
                            )
                            .map_err(|e| {
                                format!(
                                    "designed seed {seed}, {rate} B/s, {traffic:?}, {policy:?}: {e}"
                                )
                            })?;
                            if runs.first().is_some_and(|first: &Case| {
                                first.initial_state_sha256 != result.initial_state_sha256
                            }) {
                                return Err(
                                    "designed: pre-injection workers differ across runs".into()
                                );
                            }
                            runs.push(result);
                        }
                    }
                }
            }
        }
    }
    let data = Matrix {
        registration_sha256,
        measurement_ns: Workload::measured_ns(),
        ttft_target_ns: ticks(config.protocol.ttft_ms, 1_000_000)?,
        tpot_target_ns: ticks(config.protocol.tpot_ms, 1_000_000)?,
        runs,
    };
    // No successful-looking partial matrix on a replay error.
    let mut bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| format!("writing designed matrix: {e}"))
}

fn run_case(
    profile: &Profile,
    kv: u64,
    workload: &Workload,
    seed: u64,
    cell: Cell,
    policy: Policy,
) -> Result<Case, String> {
    let mut forecasts = Vec::new();
    let mut receipts = Vec::new();
    let mut neighbor_token_ns = Vec::new();
    let run = workload.run(
        profile,
        kv,
        cell,
        policy.menu,
        |id, view| {
            let forecast =
                view.forecast_actions(profile, policy.menu, policy.link, policy.compute)?;
            let winner = forecast.winner();
            forecasts.push(Forecast {
                request_id: id.0,
                winner: winner.cloned(),
                feasible_remote_cuts: view.workers.each_ref().map(|w| {
                    w.copy_plans(CopyMenu::Budgeted)
                        .iter()
                        .map(|p| p.prefix_blocks)
                        .collect()
                }),
                candidate_count: forecast.scores.len(),
                projected_phases: forecast.projected_phases,
                fell_back_to_serial: forecast.fell_back_to_serial,
            });
            Ok(winner.map(|w| (w.worker, w.action)))
        },
        |now, event| match event {
            Event::BlockReceived(dst, block) => receipts.push((now, *dst, block.0.clone())),
            Event::WorkDone(_, Phase::Decode(ids)) if ids.contains(&NEIGHBOR) => {
                neighbor_token_ns.push(now);
            }
            _ => (),
        },
    )?;
    let ledger = workload
        .arrivals()
        .iter()
        .map(|a| {
            run.ledger
                .outcome(a.id)
                .cloned()
                .map(|row| (a.id.0, row))
                .ok_or_else(|| format!("missing outcome for request {}", a.id.0))
        })
        .collect::<Result<_, _>>()?;
    let bytes = receipts.len() as u128 * BLOCK_TOKENS as u128 * u128::from(BYTES_PER_TOKEN);
    if run.ledger.delivered_bytes() != bytes {
        return Err("receipt count disagrees with physical delivered bytes".into());
    }
    Ok(Case {
        seed,
        link_bytes_per_second: cell.rate.get(),
        traffic: cell.traffic,
        policy,
        initial_state_sha256: run.initial_state_sha256,
        injected_delivered_bytes: run.injected_delivered_bytes,
        routed_delivered_bytes: run.routed_delivered_bytes,
        receipts,
        neighbor_token_ns,
        ledger,
        decisions: run.decisions,
        forecasts,
    })
}
