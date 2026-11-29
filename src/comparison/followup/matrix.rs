//! Execute only the registered continuous trace cells. Shadows never place a request.
use super::*;
use kv_crossover::{
    BLOCK_TOKENS,
    kv::BYTES_PER_TOKEN,
    ledger::Outcome,
    replay::Event,
    router::{ComputeForecast, CopyMenu, DecisionForecast, PROJECTED_PHASE_CAP},
    workload::RequestId,
};
use serde::Serialize;

const BYTES_PER_BLOCK: u64 = BLOCK_TOKENS as u64 * BYTES_PER_TOKEN;

#[derive(Clone, Copy, Debug, Serialize)]
struct Policy {
    menu: CopyMenu,
    compute: ComputeForecast,
    link: CopyForecast,
}

impl Policy {
    fn is_reference(self) -> bool {
        self.menu == CopyMenu::Longest
            && self.compute == ComputeForecast::Serial
            && self.link == CopyForecast::Nominal
    }
}

#[derive(Serialize)]
struct Audit {
    registration_sha256: &'static str,
    ttft_target_ns: u64,
    tpot_target_ns: u64,
    bytes_per_block: u64,
    projected_phase_cap: usize,
    blocks: Vec<Block>,
    runs: Vec<Run>,
}

#[derive(Serialize)]
struct Run {
    trace: &'static str,
    policy: Policy,
    ledger: Vec<(usize, Outcome)>,
    decisions: Vec<(usize, Decision)>,
    // One entry per physical block, including multiple receipts at the same tick.
    receipt_ns: Vec<u64>,
    delivered_bytes: u128,
    calibration: Option<Vec<(usize, Option<Calibration>)>>,
}

#[derive(Serialize)]
struct Decision {
    feasible_remote_cuts: [Vec<usize>; 2], // A, B; budgeted menu even on longest runs
    selected_new_bytes: u64,
    projected_phases: usize,
    fell_back_to_serial: bool,
}

#[derive(Serialize)]
struct Calibration {
    placement: (WorkerId, Action),
    serial_predicted_ttft_ns: u64,
    scheduler_predicted_ttft_ns: u64,
    scheduler_fell_back_to_serial: bool,
}

fn calibrate(
    view: &RouterView,
    profile: &Profile,
    serial: &DecisionForecast,
) -> Result<Option<Calibration>, String> {
    let Some(executed) = serial.winner() else {
        return Ok(None);
    };
    let shadow = view.forecast_actions(
        profile,
        CopyMenu::Longest,
        CopyForecast::Nominal,
        ComputeForecast::SchedulerAware,
    )?;
    // Match the executed action, not the best action under the other predictor.
    let placement = (executed.worker, executed.action);
    let same_action = shadow
        .scores
        .iter()
        .find(|s| (s.worker, s.action) == placement)
        .ok_or("executed action missing from the scheduler shadow scores")?;
    Ok(Some(Calibration {
        placement,
        serial_predicted_ttft_ns: executed.predicted_ttft_ns,
        scheduler_predicted_ttft_ns: same_action.predicted_ttft_ns,
        scheduler_fell_back_to_serial: shadow.fell_back_to_serial,
    }))
}

fn run_cell(
    trace: &'static str,
    policy: Policy,
    replay: Replay<'_>,
    profile: &Profile,
) -> Result<Run, String> {
    let mut decisions = Vec::new();
    let mut receipt_ns = Vec::new();
    let mut calibration = policy.is_reference().then(Vec::new);
    let ledger = Ledger::drain_observed_with_menu(
        replay,
        policy.menu,
        |id, view| {
            let result =
                view.forecast_actions(profile, policy.menu, policy.link, policy.compute)?;
            let winner = result.winner();
            if let Some(calibration) = &mut calibration {
                calibration.push((id.0, calibrate(view, profile, &result)?));
            }
            decisions.push((
                id.0,
                Decision {
                    feasible_remote_cuts: view.workers.each_ref().map(|w| {
                        w.copy_plans(CopyMenu::Budgeted)
                            .iter()
                            .map(|p| p.prefix_blocks)
                            .collect()
                    }),
                    selected_new_bytes: winner.map_or(0, |s| s.new_copy_bytes),
                    projected_phases: result.projected_phases,
                    fell_back_to_serial: result.fell_back_to_serial,
                },
            ));
            Ok(winner.map(|s| (s.worker, s.action)))
        },
        |now, event| {
            if matches!(event, Event::BlockReceived(..)) {
                receipt_ns.push(now);
            }
        },
    )?;
    let delivered_bytes = ledger.delivered_bytes();
    let selected_bytes: u128 = decisions
        .iter()
        .map(|(_, d)| u128::from(d.selected_new_bytes))
        .sum();
    if delivered_bytes != receipt_ns.len() as u128 * u128::from(BYTES_PER_BLOCK)
        || delivered_bytes != selected_bytes
    {
        return Err("chosen new bytes, physical receipts and drained link total disagree".into());
    }
    let ledger = decisions
        .iter()
        .map(|&(id, _)| {
            ledger
                .outcome(RequestId(id))
                .cloned()
                .map(|row| (id, row))
                .ok_or_else(|| format!("missing request {id} in ledger"))
        })
        .collect::<Result<_, _>>()?;
    Ok(Run {
        trace,
        policy,
        ledger,
        decisions,
        receipt_ns,
        delivered_bytes,
        calibration,
    })
}

pub fn run(path: &Path) -> Result<(), String> {
    // This digest also freezes the menu/compute/link grid and 4,096 phase cap.
    let (protocol, c, dir) = load_frozen(path)?;
    let profile = Profile::load(&c.vidur_a100, &dir)?;
    let mut runs = Vec::new();
    for (trace, file) in [
        ("conversation", &c.mooncake.conversation),
        ("toolagent", &c.mooncake.toolagent),
    ] {
        let feed = continuous_feed(load_source(file, &dir, protocol.end_ms)?)?;
        for menu in [CopyMenu::Longest, CopyMenu::Budgeted] {
            for compute in [ComputeForecast::Serial, ComputeForecast::SchedulerAware] {
                for link in [CopyForecast::Nominal, CopyForecast::ContentionAware] {
                    let policy = Policy {
                        menu,
                        compute,
                        link,
                    };
                    let replay = Replay::at_times(
                        feed.clone(),
                        c.protocol.link_bytes_per_second,
                        &profile,
                        c.workers.kv_bytes_each,
                    )?;
                    runs.push(
                        run_cell(trace, policy, replay, &profile)
                            .map_err(|e| format!("{trace} continuous {policy:?}: {e}"))?,
                    );
                }
            }
        }
    }
    let audit = Audit {
        registration_sha256: REGISTRATION_SHA256,
        ttft_target_ns: ticks(c.protocol.ttft_ms, NS_PER_MS)?,
        tpot_target_ns: ticks(c.protocol.tpot_ms, NS_PER_MS)?,
        bytes_per_block: BYTES_PER_BLOCK,
        projected_phase_cap: PROJECTED_PHASE_CAP,
        blocks: blocks(&protocol),
        runs,
    };
    // An error on the second trace must not leave a successful-looking partial audit.
    let mut bytes = serde_json::to_vec(&audit).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| format!("writing trace matrix: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kv_crossover::TraceRequest;

    #[test]
    fn reference_calibration_uses_executed_action_even_when_shadow_prefers_another() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("experiments/followup-v1.toml");
        let (_, config, dir) = load_frozen(&path).unwrap();
        let profile = Profile::load(&config.vidur_a100, &dir).unwrap();
        let at = |ns, id, input_length: usize, output_length: usize| {
            (
                ns,
                Arrival {
                    id: RequestId(id),
                    request: TraceRequest::parse_line(
                        &serde_json::json!({"timestamp": ns / NS_PER_MS, "input_length": input_length,
                            "output_length": output_length, "hash_ids": vec![1; input_length.div_ceil(BLOCK_TOKENS)]}).to_string(),
                    ).unwrap(),
                },
            )
        };
        let cold_block: u64 = (0..512)
            .step_by(128)
            .map(|c| profile.prefill_ns(c, 128).unwrap())
            .sum();
        let decoded: u64 = (512..544).map(|c| profile.decode_ns(&[c]).unwrap()).sum();
        let warm = cold_block + decoded + 1;
        let feed = vec![
            at(0, 1, 512, 32),
            at(warm, 2, 512, 32),
            at(warm + 1, 3, 513, 1),
        ];
        let r = Replay::at_times(
            feed,
            NonZeroU64::new(BYTES_PER_BLOCK).unwrap(),
            &profile,
            config.workers.kv_bytes_each,
        )
        .unwrap();
        let mut audit = None;
        let ledger = Ledger::drain(r, |id, view| {
            if id.0 < 3 {
                return Ok(Some((
                    WorkerId::A,
                    if id.0 == 1 {
                        Action::Recompute
                    } else {
                        Action::Wait
                    },
                )));
            }
            let serial = view.forecast_actions(
                &profile,
                CopyMenu::Longest,
                CopyForecast::Nominal,
                ComputeForecast::Serial,
            )?;
            let shadow = view.forecast_actions(
                &profile,
                CopyMenu::Longest,
                CopyForecast::Nominal,
                ComputeForecast::SchedulerAware,
            )?;
            assert_eq!(shadow.winner().unwrap().worker, WorkerId::A);
            let score = calibrate(view, &profile, &serial)?.unwrap();
            assert_eq!(score.placement, (WorkerId::B, Action::Recompute));
            assert!(shadow.winner().unwrap().predicted_ttft_ns < score.scheduler_predicted_ttft_ns);
            let placement = score.placement;
            audit = Some(score);
            Ok(Some(placement))
        })
        .unwrap();
        let score = audit.unwrap();
        let actual =
            cold_block + profile.prefill_ns(512, 1).unwrap() + profile.decode_ns(&[513]).unwrap();
        assert_eq!(
            ledger.outcome(RequestId(3)).unwrap().ttft_ns(),
            Some(actual)
        );
        assert_eq!(score.scheduler_predicted_ttft_ns, actual);
        assert_eq!(score.serial_predicted_ttft_ns, actual);
    }
}
