//! Execute the registered synthetic workload without loading any trace.
pub mod matrix;
use super::*;
use kv_crossover::{
    replay::{
        BlockId, Event, Phase,
        designed::{self, Cell, Decision, NEIGHBOR, PROBE, Traffic, Workload},
    },
    router::CopyMenu,
    workload::{RequestId, sha256_hex},
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{self, Write as _},
};

const COPY_BYTES: u128 = 768 << 20;
const PROBE_NS: u64 = 5_000_000_000;

#[derive(Deserialize)]
struct Registration {
    protocol_version: u32,
    baseline: VerifiedFile,
    designed: Grid,
    matrix: Option<matrix::Factors>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grid {
    link_bytes_per_second: [u64; 4],
    traffic: [Traffic; 3],
    seeds: [u64; 3],
    family_orders: [[u64; 3]; 3],
    measure_start_ms: u64,
    measure_stop_ms: u64,
}

impl Grid {
    fn verify(&self) -> Result<(), String> {
        if self.link_bytes_per_second != designed::RATES
            || self.traffic != designed::TRAFFIC
            || self.seeds != designed::SEEDS
            || self.family_orders != designed::ORDERS
            || (self.measure_start_ms..self.measure_stop_ms) != designed::MEASURE_MS
        {
            return Err("designed: grid differs from the frozen v1 registration".into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Check {
    seed: u64,
    link_bytes_per_second: u64,
    traffic: Traffic,
    offered_id_tick_ns: Vec<(usize, u64)>,
    measured_id_tick_ns: Vec<(usize, u64)>,
    initial_state_sha256: String,
    neighbor_outputs_before_probe: usize,
    probe_receipt_ns: u64,
    injected_receipt_ns: Option<u64>,
    injected_delivered_bytes: u128,
    routed_delivered_bytes: u128,
    decisions: Vec<Decision>,
}

fn load(path: &Path) -> Result<(Registration, Config, Profile, String), String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let input = fs::read_to_string(path).map_err(|e| err(e.to_string()))?;
    let reg: Registration = toml::from_str(&input).map_err(|e| err(e.to_string()))?;
    if reg.protocol_version != 1 {
        return Err(err(
            "designed commands support protocol_version = 1 only".into()
        ));
    }
    reg.designed.verify().map_err(err)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let baseline = reg.baseline.read(dir)?;
    let baseline_path = reg.baseline.path(dir);
    let c: Config =
        toml::from_str(&baseline).map_err(|e| format!("{}: {e}", baseline_path.display()))?;
    validate_protocol(&c)?;
    let p = Profile::load(
        &c.vidur_a100,
        baseline_path.parent().unwrap_or(Path::new(".")),
    )?;
    let saved_ns = (0..6_144)
        .step_by(profile::CHUNK)
        .try_fold(0, |sum, cached| {
            Ok::<_, String>(sum + p.prefill_ns(cached, profile::CHUNK)?)
        })?;
    if saved_ns != 834_695_791 {
        return Err(format!(
            "designed: unexpected cold prefix prefill cost {saved_ns} ns"
        ));
    }
    Ok((reg, c, p, sha256_hex(input)))
}

pub fn check(path: &Path) -> Result<(), String> {
    let (reg, c, p, _) = load(path)?;
    let mut checks = Vec::new();
    for (seed, order) in reg
        .designed
        .seeds
        .into_iter()
        .zip(reg.designed.family_orders)
    {
        let workload = Workload::new(seed)?;
        for bytes_per_second in reg.designed.link_bytes_per_second {
            let rate = NonZeroU64::new(bytes_per_second).ok_or("designed: zero link rate")?;
            for traffic in reg.designed.traffic {
                let case = check_case(
                    &p,
                    c.workers.kv_bytes_each,
                    &workload,
                    seed,
                    order[0],
                    Cell { rate, traffic },
                )
                .map_err(|e| format!("designed seed {seed}, {rate} B/s, {traffic:?}: {e}"))?;
                if checks.first().is_some_and(|first: &Check| {
                    first.initial_state_sha256 != case.initial_state_sha256
                }) {
                    return Err("designed: pre-injection workers differ across checks".into());
                }
                checks.push(case);
            }
        }
    }
    let data = serde_json::to_string_pretty(&checks).map_err(|e| e.to_string())?;
    writeln!(io::stdout().lock(), "{data}").map_err(|e| format!("writing designed checks: {e}"))
}

fn check_case(
    p: &Profile,
    kv: u64,
    workload: &Workload,
    seed: u64,
    family: u64,
    cell: Cell,
) -> Result<Check, String> {
    let independent = cell.traffic == Traffic::Independent;
    let joinable = cell.traffic == Traffic::Joinable;
    let mut arrivals = Vec::new();
    let mut receipts = Vec::new();
    let mut emitted = BTreeMap::new();
    let mut neighbor_outputs_before_probe = 0;
    let run = workload.run(
        p,
        kv,
        cell,
        CopyMenu::Budgeted,
        |id, view| {
            // Fixed witness: request and then join the same whole prefix at
            // the tied tick. Use local-only choices for the other arrivals.
            if matches!(id.0, 8 | 9) {
                Ok(Some((WorkerId::B, Action::Transfer { prefix_blocks: 12 })))
            } else {
                let scores = view.action_scores(p, None)?;
                Ok(earliest(&scores).map(|s| (s.placement.worker, s.action)))
            }
        },
        |now, event| match event {
            Event::Arrival(id) => arrivals.push((id.0, now)),
            Event::BlockReceived(dst, block) => receipts.push((now, *dst, block.clone())),
            Event::WorkDone(worker, Phase::Decode(ids)) => {
                for id in ids {
                    *emitted.entry(*id).or_insert(0) += 1;
                    if *worker == WorkerId::B && *id == NEIGHBOR && now < PROBE_NS {
                        neighbor_outputs_before_probe += 1;
                    }
                }
            }
            _ => (),
        },
    )?;
    let offered: Vec<_> = workload
        .arrivals()
        .iter()
        .map(|a| (a.id.0, a.request.arrival_ms * 1_000_000))
        .collect();
    if arrivals != offered || neighbor_outputs_before_probe == 0 {
        return Err("offered IDs/ticks differ or neighbor did not emit before the probe".into());
    }
    if !emitted.into_iter().eq(workload
        .arrivals()
        .iter()
        .map(|a| (a.id, a.request.output_length)))
    {
        return Err("fixed witness did not emit the registered output counts".into());
    }
    let measured_id_tick_ns: Vec<_> = offered
        .iter()
        .copied()
        .filter(|(_, t)| Workload::measured_ns().contains(t))
        .collect();
    if run
        .ledger
        .measured_outcomes(Workload::measured_ns())
        .count()
        != 9
        || !run.decisions.iter().map(|d| d.request_id).eq(PROBE.0..=16)
    {
        return Err("unexpected measured cohort".into());
    }
    for (decision, joins) in [(&run.decisions[0], joinable), (&run.decisions[1], true)] {
        if decision.new_copy_bytes as u128 != if joins { 0 } else { COPY_BYTES }
            || decision.joined_batches != usize::from(joins)
            || decision.joined_remaining_bytes != if joins { COPY_BYTES } else { 0 }
            || decision.independent_batches != usize::from(independent)
        {
            return Err(format!(
                "unexpected exposure or selected join: {decision:?}"
            ));
        }
    }
    let expected_injected = if independent || joinable {
        COPY_BYTES
    } else {
        0
    };
    let expected_routed = if joinable { 0 } else { COPY_BYTES };
    if (run.injected_delivered_bytes, run.routed_delivered_bytes)
        != (expected_injected, expected_routed)
    {
        return Err("wrong physical byte attribution after drain".into());
    }
    // Both batches in the independent setup start at exactly the same tick.
    // Equal-sized work on the shared link finishes at 2x the isolated delay.
    let receipt_ns = PROBE_NS
        + (COPY_BYTES * 1_000_000_000 * if independent { 2 } else { 1 })
            .div_ceil(u128::from(cell.rate.get())) as u64;
    let families = [independent.then_some(4), Some(family)];
    let expected_receipts = families.into_iter().flatten().flat_map(|f| {
        (1..=12).map(move |n| {
            (
                receipt_ns,
                WorkerId::B,
                BlockId((1..=n).map(|i| f * 100 + i).collect()),
            )
        })
    });
    let observed_receipt_ns = receipts.last().ok_or("no physical block receipts")?.0;
    if !receipts.into_iter().eq(expected_receipts) {
        return Err("actual block receipts differ in tick, destination, identity or count".into());
    }
    for id in [PROBE, RequestId(9)] {
        if run
            .ledger
            .outcome(id)
            .and_then(|outcome| outcome.ttft_ns())
            .is_none_or(|ttft| ttft <= receipt_ns - PROBE_NS)
        {
            return Err(format!(
                "request {}: expected a first token after receipt",
                id.0
            ));
        }
    }
    Ok(Check {
        seed,
        link_bytes_per_second: cell.rate.get(),
        traffic: cell.traffic,
        offered_id_tick_ns: offered,
        measured_id_tick_ns,
        initial_state_sha256: run.initial_state_sha256,
        neighbor_outputs_before_probe,
        probe_receipt_ns: observed_receipt_ns,
        injected_receipt_ns: (expected_injected != 0).then_some(observed_receipt_ns),
        injected_delivered_bytes: run.injected_delivered_bytes,
        routed_delivered_bytes: run.routed_delivered_bytes,
        decisions: run.decisions,
    })
}
