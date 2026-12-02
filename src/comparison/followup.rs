//! Follow-up registration and its original-window-only verification gate.
pub mod matrix;
pub mod regret;
pub mod replication;
pub mod scoring;

use super::*;
use kv_crossover::{
    router::{CopyOpportunity, ForecastWinner},
    workload::sha256_hex,
};
use std::io::{self, Write as _};

const NS_PER_MS: u64 = 1_000_000;
// Follow-up v1 registration (frozen at commit 3a35ede) before any held-out
// execution. This also pins the baseline digest, without relying on the
// call-site config path.
const REGISTRATION_SHA256: &str =
    "e282f56e115927bb00eee1b0d4029aa54a002cc14eff0858a4caf4e0d8e6c466";

#[derive(Deserialize)]
struct Registration {
    protocol_version: u32,
    baseline: VerifiedFile,
    trace: TraceProtocol,
}

#[derive(Deserialize)]
struct TraceProtocol {
    load_multiplier: f64,
    start_ms: u64,
    end_ms: u64,
    block_count: u64,
    warmup_ms: u64,
    measure_ms: u64,
    followup_ms: u64,
    replication_policies: [String; 2],
}

impl TraceProtocol {
    fn verify(&self, p: &Protocol) -> Result<(), String> {
        let latest_primary_end = p.measurement_windows_ms.iter().map(|w| w[1]).max();
        let last = latest_primary_end.and_then(|end| end.checked_add(p.followup_ms));
        if self.load_multiplier != 1.
            || self.replication_policies != ["nominal", "aware"]
            || (self.warmup_ms, self.followup_ms) != (p.warmup_ms, p.followup_ms)
            // Never feed later-window arrivals to this gate, even with a modified baseline file.
            || self.start_ms != 300_000
            || Some(self.start_ms) != last
            || self.measure_ms == 0
            || self.block_count == 0
        {
            return Err("trace: expected 1x nominal/aware blocks after the primary follow-up, with matched warm-up and follow-up durations".into());
        }
        let block_ms = self
            .warmup_ms
            .checked_add(self.measure_ms)
            .and_then(|n| n.checked_add(self.followup_ms))
            .ok_or("trace: block duration overflow")?;
        let span = self
            .end_ms
            .checked_sub(self.start_ms)
            .ok_or("trace: end precedes start")?;
        if span / block_ms != self.block_count {
            return Err(
                "trace.block_count disagrees with the number of complete source-time blocks".into(),
            );
        }
        Ok(())
    }
}

fn load(path: &Path, input: &str) -> Result<(TraceProtocol, Config, PathBuf), String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let registration: Registration = toml::from_str(input).map_err(|e| err(e.to_string()))?;
    if registration.protocol_version != 1 {
        return Err(err("follow-up supports protocol_version = 1 only".into()));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let baseline_path = registration.baseline.path(dir);
    let baseline = registration.baseline.read(dir)?;
    let c: Config =
        toml::from_str(&baseline).map_err(|e| format!("{}: {e}", baseline_path.display()))?;
    registration.trace.verify(&c.protocol).map_err(err)?;
    let base_dir = baseline_path.parent().unwrap_or(Path::new(".")).to_owned();
    Ok((registration.trace, c, base_dir))
}

fn load_frozen(path: &Path) -> Result<(TraceProtocol, Config, PathBuf), String> {
    let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if sha256_hex(&input) != REGISTRATION_SHA256 {
        return Err(format!(
            "{}: expected the unchanged S17 v1 registration (SHA-256 {REGISTRATION_SHA256})",
            path.display()
        ));
    }
    let (protocol, c, dir) = load(path, &input)?;
    validate_protocol(&c)?;
    Ok((protocol, c, dir))
}

#[derive(serde::Serialize)]
struct Block {
    reset_ms: u64,
    measure_ms: [u64; 2],
    feed_end_ms: u64,
}

fn blocks(t: &TraceProtocol) -> Vec<Block> {
    // TraceProtocol::verify checked the block duration and complete span.
    let span = t.warmup_ms + t.measure_ms + t.followup_ms;
    (0..t.block_count)
        .map(|i| {
            let reset_ms = t.start_ms + i * span;
            let start = reset_ms + t.warmup_ms;
            Block {
                reset_ms,
                measure_ms: [start, start + t.measure_ms],
                feed_end_ms: reset_ms + span,
            }
        })
        .collect()
}

fn continuous_feed(rows: Vec<Arrival>) -> Result<Vec<(u64, Arrival)>, String> {
    rows.into_iter()
        .filter(|a| profile::supported(&a.request))
        .map(|a| Ok((ticks(a.request.arrival_ms, NS_PER_MS)?, a)))
        .collect()
}

fn load_source(file: &VerifiedFile, dir: &Path, end_ms: u64) -> Result<Vec<Arrival>, String> {
    let rows = file.load_arrivals(dir)?;
    if rows.last().unwrap().request.arrival_ms != end_ms {
        return Err(format!(
            "{}: last source tick disagrees with trace.end_ms",
            file.path(dir).display()
        ));
    }
    Ok(rows)
}

pub fn check(path: &Path) -> Result<(), String> {
    let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (trace_protocol, c, base_dir) = load(path, &input)?;
    let p = &c.protocol;
    let base_dir = base_dir.as_path();
    let profile = Profile::load(&c.vidur_a100, base_dir)?;
    let mut data = String::from(
        "trace,load,window_start_ms,control,request_id,source_ms,measured,remote_plan,contested,exposed,funnel_flip,nominal_worker,nominal_action,nominal_prefix_blocks,nominal_predicted_ttft_ns,aware_worker,aware_action,aware_prefix_blocks,aware_predicted_ttft_ns\n",
    );
    let mut fixture_runs = 0;
    for (trace, file) in [
        ("conversation", &c.mooncake.conversation),
        ("toolagent", &c.mooncake.toolagent),
    ] {
        let rows = load_source(file, base_dir, trace_protocol.end_ms)?;
        for &load in &p.offered_load_multipliers {
            let factor = scale(load)?;
            for &bounds @ [start, _] in &p.measurement_windows_ms {
                let ResetWindow {
                    measured_ns: window,
                    arrivals,
                } = reset_window(p, bounds, factor, &rows)?;
                let stem = format!("{trace},{load},{start}");
                let gate = |arrivals, unique, fixture, data: &mut String| {
                    check_run(
                        &profile,
                        &c,
                        arrivals,
                        &window,
                        GateCase {
                            stem: &stem,
                            unique,
                            fixture,
                        },
                        data,
                    )
                    .map_err(|e| format!("{stem}: {e}"))
                };
                let fixture = trace == "toolagent" && load == 1. && start == 120_000;
                if fixture {
                    let mut unique = arrivals.clone();
                    for (_, a) in &mut unique {
                        a.request.make_prefix_unique(a.id);
                    }
                    gate(unique, true, true, &mut data)?;
                }
                gate(arrivals, false, fixture, &mut data)?;
                fixture_runs += usize::from(fixture);
            }
        }
    }
    if fixture_runs != 1 {
        return Err("check-followup: missing original toolagent 1x window at 120000 ms".into());
    }
    io::stdout()
        .lock()
        .write_all(data.as_bytes())
        .map_err(|e| format!("writing gate CSV: {e}"))?;
    eprintln!(
        "Verified source bounds ({} complete blocks per trace) and original-window fixtures only",
        trace_protocol.block_count
    );
    Ok(())
}

struct GateCase<'a> {
    stem: &'a str,
    unique: bool,
    fixture: bool,
}

// This probe never picks from the shadow scores. Exercise the same nominal executor
// both ways and compare its entire serialized ledger, including unmeasured arrivals.
fn check_run(
    profile: &Profile,
    c: &Config,
    arrivals: Vec<(u64, Arrival)>,
    window: &Range<u64>,
    GateCase {
        stem,
        unique,
        fixture,
    }: GateCase<'_>,
    data: &mut String,
) -> Result<(), String> {
    let replay = || {
        Replay::at_times(
            arrivals.clone(),
            c.protocol.link_bytes_per_second,
            profile,
            c.workers.kv_bytes_each,
        )
    };
    let baseline = Ledger::drain(replay()?, |_, v| choose("nominal", v, profile))?;
    let mut stream = arrivals.iter();
    let mut measured = [0; 5];
    let mut fixture_seen = false;
    let ledger = Ledger::drain(replay()?, |id, view| {
        let (at, a) = stream
            .next()
            .filter(|(_, a)| a.id == id)
            .ok_or("diagnostic stream differs from source")?;
        let o = view.copy_opportunity(profile)?;
        let chosen = choose("nominal", view, profile)?;
        if o.nominal.map(|w| (w.worker, w.action)) != chosen {
            return Err("diagnostic disagrees with nominal choice".into());
        }
        let flip = o.funnel_flip();
        if (o.contested && !o.remote_plan)
            || (o.exposed && !o.contested)
            || (flip != o.winner_changed())
        {
            return Err("opportunity flags are not nested".into());
        }
        if unique && o.remote_plan {
            return Err("request-unique control advertised a remote plan".into());
        }
        if fixture && id.0 == 1076 {
            fixture_seen = true;
            if !unique {
                check_1076(view, profile, &o)?;
            }
        }
        let in_window = window.contains(at);
        if in_window {
            for (total, flag) in
                measured
                    .iter_mut()
                    .zip([true, o.remote_plan, o.contested, o.exposed, flip])
            {
                *total += usize::from(flag);
            }
        }
        let control = if unique { "unique" } else { "ordinary" };
        writeln!(
            data,
            "{stem},{control},{},{},{in_window},{},{},{},{flip},{},{}",
            id.0,
            a.request.arrival_ms,
            o.remote_plan,
            o.contested,
            o.exposed,
            winner_columns(o.nominal),
            winner_columns(o.aware)
        )
        .unwrap();
        Ok(chosen)
    })?;
    if stream.next().is_some() || (fixture && !fixture_seen) {
        return Err("diagnostic missed arrivals or the 1076 fixture".into());
    }
    let summary = ledger.summarize(window.clone(), 0, 0)?;
    if (measured[0], measured[2]) != (summary.offered, summary.contested)
        || measured.windows(2).any(|w| w[0] < w[1])
    {
        return Err("measured diagnostic funnel disagrees with the ledger".into());
    }
    let csv = |l: &Ledger| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        l.write_csv(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    };
    if summary.run_delivered_bytes
        != baseline
            .summarize(window.clone(), 0, 0)?
            .run_delivered_bytes
        || baseline.first_placement_difference(&ledger)?.is_some()
        || csv(&baseline)? != csv(&ledger)?
    {
        return Err("diagnostic changed the nominal replay".into());
    }
    Ok(())
}

fn check_1076(view: &RouterView, profile: &Profile, o: &CopyOpportunity) -> Result<(), String> {
    let action = Action::Transfer { prefix_blocks: 14 };
    let expected = Some(ForecastWinner {
        worker: WorkerId::A,
        action,
        predicted_ttft_ns: 20_773_987_577,
    });
    if !o.remote_plan
        || !o.contested
        || o.exposed
        || o.funnel_flip()
        || o.nominal != expected
        || o.aware != expected
    {
        return Err(
            "1076 fixture: expected the same 14-block winner with masked contention".into(),
        );
    }
    for (forecast, ready) in [
        (CopyForecast::Nominal, 10_000_000),
        (CopyForecast::ContentionAware, 20_000_000),
    ] {
        if !view
            .action_scores(profile, Some(forecast))?
            .iter()
            .any(|s| {
                s.action == action
                    && s.placement.worker == WorkerId::A
                    && s.predicted_blocks_ready_ns == ready
            })
        {
            return Err(format!(
                "1076 fixture: {forecast:?} readiness is not {ready} ns"
            ));
        }
    }
    Ok(())
}

fn winner_columns(winner: Option<ForecastWinner>) -> String {
    let Some(w) = winner else { return ",,,".into() };
    let (action, blocks) = match w.action {
        Action::Wait => ("wait", 0),
        Action::Recompute => ("recompute", 0),
        Action::Transfer { prefix_blocks } => ("transfer", prefix_blocks),
    };
    format!("{:?},{action},{blocks},{}", w.worker, w.predicted_ttft_ns)
}
