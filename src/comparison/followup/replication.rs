//! Run the frozen serial/longest pair at original speed, independently through drain.
use super::*;
use kv_crossover::{ledger::Outcome, workload::RequestId};
use serde::Serialize;

#[derive(Serialize)]
struct Audit {
    registration_sha256: String,
    ttft_target_ns: u64,
    tpot_target_ns: u64,
    blocks: Vec<Block>,
    traces: Vec<TraceRuns>,
}

#[derive(Serialize)]
struct TraceRuns {
    trace: &'static str,
    reset: Vec<Pair>, // Same order as Audit::blocks.
    continuous: Pair,
}

#[derive(Serialize)]
struct Pair {
    // Ledger ticks are relative to this origin; the first difference below is absolute.
    origin_ms: u64,
    nominal: Run,
    aware: Run,
    opportunities: Vec<(usize, CopyOpportunity)>,
    first_difference_source_ns_and_id: Option<(u64, usize)>,
}

#[derive(Serialize)]
struct Run {
    ledger: Vec<(usize, Outcome)>,
    delivered_bytes: u128,
}

pub fn run(path: &Path) -> Result<(), String> {
    let (protocol, c, dir) = load_frozen(path)?;
    let profile = Profile::load(&c.vidur_a100, &dir)?;
    let blocks = blocks(&protocol);
    let mut traces = Vec::new();
    for (trace, file) in [
        ("conversation", &c.mooncake.conversation),
        ("toolagent", &c.mooncake.toolagent),
    ] {
        let rows = load_source(file, &dir, protocol.end_ms)?;
        let mut reset = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let window = reset_window(&c.protocol, b.measure_ms, NS_PER_MS, &rows)?;
            reset.push(
                pair(&c, &profile, b.reset_ms, window.arrivals)
                    .map_err(|e| format!("{trace} reset block {}: {e}", i + 1))?,
            );
        }
        let continuous = pair(&c, &profile, 0, continuous_feed(rows)?)
            .map_err(|e| format!("{trace} continuous: {e}"))?;
        traces.push(TraceRuns {
            trace,
            reset,
            continuous,
        });
    }
    let audit = Audit {
        registration_sha256: REGISTRATION_SHA256.to_owned(),
        ttft_target_ns: ticks(c.protocol.ttft_ms, NS_PER_MS)?,
        tpot_target_ns: ticks(c.protocol.tpot_ms, NS_PER_MS)?,
        blocks,
        traces,
    };
    // A replay error, including one on the second trace, must not emit a partial audit.
    let mut bytes = serde_json::to_vec(&audit).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| format!("writing follow-up audit: {e}"))
}

fn pair(
    c: &Config,
    profile: &Profile,
    origin_ms: u64,
    arrivals: Vec<(u64, Arrival)>,
) -> Result<Pair, String> {
    let ids: Vec<RequestId> = arrivals.iter().map(|(_, a)| a.id).collect();
    let replay = |arrivals| {
        Replay::at_times(
            arrivals,
            c.protocol.link_bytes_per_second,
            profile,
            c.workers.kv_bytes_each,
        )
    };
    let mut opportunities = Vec::new();
    let nominal = Ledger::drain(replay(arrivals.clone())?, |id, view| {
        let chosen = choose("nominal", view, profile)?;
        let o = view.copy_opportunity(profile)?;
        if o.nominal.map(|w| (w.worker, w.action)) != chosen
            || (o.contested && !o.remote_plan)
            || (o.exposed && !o.contested)
            || (o.funnel_flip() != o.winner_changed())
        {
            return Err("shadow diagnostic disagrees with nominal choice or is not nested".into());
        }
        opportunities.push((id.0, o));
        Ok(chosen)
    })
    .map_err(|e| format!("nominal: {e}"))?;
    let aware = Ledger::drain(replay(arrivals)?, |_, view| choose("aware", view, profile))
        .map_err(|e| format!("aware: {e}"))?;
    let origin_ns = ticks(origin_ms, NS_PER_MS)?;
    let first_difference_source_ns_and_id = nominal
        .first_placement_difference(&aware)?
        .map(|(tick, id)| {
            origin_ns
                .checked_add(tick)
                .map(|source_ns| (source_ns, id.0))
                .ok_or("source clock overflow")
        })
        .transpose()?;
    let report = |l: Ledger| -> Result<Run, String> {
        let ledger = ids
            .iter()
            .map(|&id| {
                l.outcome(id)
                    .cloned()
                    .map(|row| (id.0, row))
                    .ok_or_else(|| format!("missing request {} in ledger", id.0))
            })
            .collect::<Result<_, _>>()?;
        Ok(Run {
            ledger,
            delivered_bytes: l.delivered_bytes(),
        })
    };
    Ok(Pair {
        origin_ms,
        nominal: report(nominal)?,
        aware: report(aware)?,
        opportunities,
        first_difference_source_ns_and_id,
    })
}
