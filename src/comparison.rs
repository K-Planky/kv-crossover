//! Pair on the offered stream, not on the requests that happened to finish.
mod burst;
mod controls;
pub mod designed;
pub mod followup;
pub mod inspect;
use crate::figure;
use kv_crossover::{
    ledger::{Ledger, Summary},
    profile::{self, Profile},
    replay::Replay,
    replay::WorkerId,
    router::{Action, ActionScore, CopyForecast, RouterView, earliest},
    workload::{Arrival, VerifiedFile},
};
use plotters::prelude::*;
use serde::Deserialize;
use std::{
    fmt::Write,
    fs,
    num::NonZeroU64,
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
pub struct Config {
    protocol: Protocol,
    workers: Workers,
    vidur_a100: VerifiedFile,
    mooncake: Traces,
    pub crossover: crate::figure::Grid,
}
#[derive(Deserialize)]
struct Traces {
    conversation: VerifiedFile,
    toolagent: VerifiedFile,
}
#[derive(Deserialize)]
struct Workers {
    count: usize,
    kv_bytes_each: u64,
}
#[derive(Deserialize)]
struct Protocol {
    measurement_windows_ms: Vec<[u64; 2]>,
    warmup_ms: u64,
    followup_ms: u64,
    offered_load_multipliers: Vec<f64>,
    link_bytes_per_second: NonZeroU64,
    ttft_ms: u64,
    tpot_ms: u64,
    subset: String,
    seeds: Vec<u64>,
    prefill_chunk_tokens: usize,
    decode_batch_cap: usize,
}
const POLICIES: [&str; 4] = ["shortest", "local", "nominal", "aware"];
struct Outputs {
    windows: String,
    deltas: String,
    pooled: String,
}
fn save(path: PathBuf, data: String) -> Result<(), String> {
    fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
}
fn ticks(ms: u64, ns_per_ms: u64) -> Result<u64, String> {
    ms.checked_mul(ns_per_ms)
        .ok_or_else(|| "protocol: timestamp overflow".into())
}
fn scale(load: f64) -> Result<u64, String> {
    let n = 1e6 / load;
    if !(1.0..=1e12).contains(&n) || n.fract() != 0. {
        return Err(
            "offered_load_multipliers: require 1..=10^12 integral replay ns per source ms".into(),
        );
    }
    Ok(n as u64)
}

struct ResetWindow {
    measured_ns: Range<u64>,
    arrivals: Vec<(u64, Arrival)>,
}

fn reset_window(
    p: &Protocol,
    [start, end]: [u64; 2],
    factor: u64,
    rows: &[Arrival],
) -> Result<ResetWindow, String> {
    let origin = start
        .checked_sub(p.warmup_ms)
        .ok_or("measurement_windows_ms: insufficient warmup")?;
    let stop = end
        .checked_add(p.followup_ms)
        .ok_or("followup_ms overflow")?;
    if start >= end {
        return Err("measurement_windows_ms: non-positive window".into());
    }
    let window = ticks(start - origin, factor)?..ticks(end - origin, factor)?;
    let arrivals = rows
        .iter()
        .filter(|a| {
            (origin..stop).contains(&a.request.arrival_ms) && profile::supported(&a.request)
        })
        .map(|a| Ok((ticks(a.request.arrival_ms - origin, factor)?, a.clone())))
        .collect::<Result<_, String>>()?;
    Ok(ResetWindow {
        measured_ns: window,
        arrivals,
    })
}

fn primary_scores(
    policy: &str,
    view: &RouterView,
    profile: &Profile,
) -> Result<Vec<ActionScore>, String> {
    let forecast = match policy {
        "nominal" => Some(CopyForecast::Nominal),
        "aware" => Some(CopyForecast::ContentionAware),
        "shortest" | "local" => None,
        _ => unreachable!(),
    };
    view.action_scores(profile, forecast)
}

fn primary_winner<'a>(policy: &str, scores: &'a [ActionScore]) -> Option<&'a ActionScore> {
    if policy == "shortest" {
        scores
            .iter()
            .min_by_key(|s| (s.placement.queued_and_active, s.placement.worker))
    } else {
        earliest(scores)
    }
}

fn choose(
    policy: &str,
    view: &RouterView,
    profile: &Profile,
) -> Result<Option<(WorkerId, Action)>, String> {
    let scores = primary_scores(policy, view, profile)?;
    Ok(primary_winner(policy, &scores).map(|s| (s.placement.worker, s.action)))
}

fn diagnostics(s: &Summary) -> String {
    let actions = |name| s.action_counts.get(name).copied().unwrap_or(0).to_string();
    [
        s.offered.to_string(),
        s.on_time.to_string(),
        s.goodput_per_second.to_string(),
        s.on_time_fraction
            .map(|v| v.to_string())
            .unwrap_or_default(),
        s.ttft_misses.to_string(),
        s.tpot_misses.to_string(),
        s.incomplete.to_string(),
        s.p95_ttft_ns.map(|v| v.to_string()).unwrap_or_default(),
        s.run_delivered_bytes.to_string(),
        actions("wait"),
        actions("recompute"),
        actions("transfer"),
        actions("none"),
        s.contested.to_string(),
    ]
    .join(",")
}

fn validate_protocol(c: &Config) -> Result<(), String> {
    let p = &c.protocol;
    if c.workers.count != 2
        || (p.prefill_chunk_tokens, p.decode_batch_cap) != (profile::CHUNK, profile::BATCH)
        || !p.seeds.is_empty()
        || p.subset != "positive input and output; input + output <= 8192 tokens"
    {
        return Err("protocol: unsupported worker count, scheduler caps, seeds or subset".into());
    }
    if p.measurement_windows_ms.is_empty()
        || p.measurement_windows_ms
            .windows(2)
            .any(|w| w[0][0] >= w[1][0])
        || p.offered_load_multipliers.is_empty()
        || p.offered_load_multipliers.windows(2).any(|w| w[0] >= w[1])
    {
        return Err(
            "protocol: need increasing measurement window starts and offered load multipliers"
                .into(),
        );
    }
    Ok(())
}

pub fn run(c: Config, dir: &Path, out: &Path) -> Result<(), String> {
    validate_protocol(&c)?;
    let p = &c.protocol;
    let profile = Profile::load(&c.vidur_a100, dir)?;
    let ttft = ticks(p.ttft_ms, 1_000_000)?;
    let tpot = ticks(p.tpot_ms, 1_000_000)?;
    let mut data = Outputs {
        windows: "trace,load,window_start_ms,start_ns,end_ns,policy,offered,on_time,goodput_per_s,on_time_fraction,ttft_misses,tpot_misses,incomplete,p95_ttft_ns,run_bytes,wait,recompute,transfer,none,contested\n".into(),
        deltas: "trace,load,window_start_ms,aware_minus_nominal_per_s,nominal_minus_local_per_s,nominal_contested,offered,nominal_contested_fraction\n".into(),
        pooled: "trace,load,policy,offered_per_s,goodput_per_s\n".into(),
    };
    for (trace, file) in [
        ("conversation", c.mooncake.conversation),
        ("toolagent", c.mooncake.toolagent),
    ] {
        let rows = file.load_arrivals(dir)?;
        let mut curves: [Vec<(f64, f64)>; 4] = Default::default();
        for &load in &p.offered_load_multipliers {
            let factor = scale(load)?;
            let mut duration = 0f64;
            let mut offered = 0;
            let mut successes = [0; 4];
            for &bounds @ [start, _] in &p.measurement_windows_ms {
                let ResetWindow {
                    measured_ns: window,
                    arrivals,
                } = reset_window(p, bounds, factor, &rows)?;
                let n = arrivals
                    .iter()
                    .filter(|(at, _)| window.contains(at))
                    .count();
                offered += n;
                duration += (window.end - window.start) as f64 / 1e9;
                if load == 1.0 {
                    controls::run(
                        &arrivals,
                        &profile,
                        out,
                        &format!("{trace}-{load}-{start}"),
                        p.link_bytes_per_second,
                        c.workers.kv_bytes_each,
                    )?;
                }
                let mut goodputs = [0.; 4];
                let mut contested = 0;
                for (i, policy) in POLICIES.iter().enumerate() {
                    let replay = Replay::at_times(
                        arrivals.clone(),
                        p.link_bytes_per_second,
                        &profile,
                        c.workers.kv_bytes_each,
                    )?;
                    let ledger = if trace == "toolagent" && start == 120_000 && load == 1. {
                        burst::drain(replay, policy, &profile, out, &arrivals)
                    } else {
                        Ledger::drain(replay, |_, view| choose(policy, view, &profile))
                    }
                    .map_err(|e| format!("{trace} load {load} window {start} {policy}: {e}"))?;
                    let s = ledger.summarize(window.clone(), ttft, tpot)?;
                    if s.offered != n {
                        return Err("ledger cohort differs from input".into());
                    }
                    let path = out.join(format!("{trace}-{load}-{start}-{policy}.csv"));
                    ledger
                        .write_csv(
                            fs::File::create(&path)
                                .map_err(|e| format!("{}: {e}", path.display()))?,
                        )
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    successes[i] += s.on_time;
                    goodputs[i] = s.goodput_per_second;
                    if *policy == "nominal" {
                        contested = s.contested
                    }
                    writeln!(
                        data.windows,
                        "{trace},{load},{start},{},{},{policy},{}",
                        window.start,
                        window.end,
                        diagnostics(&s)
                    )
                    .unwrap();
                }
                writeln!(
                    data.deltas,
                    "{trace},{load},{start},{},{},{contested},{n},{}",
                    goodputs[3] - goodputs[2],
                    goodputs[2] - goodputs[1],
                    if n == 0 {
                        String::new()
                    } else {
                        (contested as f64 / n as f64).to_string()
                    }
                )
                .unwrap();
            }
            for (i, policy) in POLICIES.iter().enumerate() {
                let x = offered as f64 / duration;
                let y = successes[i] as f64 / duration;
                curves[i].push((x, y));
                writeln!(data.pooled, "{trace},{load},{policy},{x},{y}").unwrap();
            }
        }
        plot(out, trace, &curves)?;
    }
    for (name, contents) in [
        ("windows.csv", data.windows),
        ("deltas.csv", data.deltas),
        ("pooled.csv", data.pooled),
    ] {
        save(out.join(name), contents)?;
    }
    Ok(())
}

// Shared axes and separate panels keep even exactly coincident curves legible.
fn plot(dir: &Path, trace: &str, curves: &[Vec<(f64, f64)>; 4]) -> Result<(), String> {
    let path = dir.join(format!("{trace}-goodput.svg"));
    let canvas = SVGBackend::new(&path, (900, 660)).into_drawing_area();
    let err = |e| format!("{}: {e}", path.display());
    figure::paper(&canvas).map_err(err)?;
    let canvas = canvas
        .titled(
            &format!("{trace}: on-time arrivals, pooled across windows"),
            ("Arial", 25)
                .into_font()
                .style(FontStyle::Bold)
                .color(&figure::INK),
        )
        .map_err(err)?;
    let (x, y) = curves
        .iter()
        .flatten()
        .fold((0.01f64, 0.01f64), |(x, y), &(a, b)| (x.max(a), y.max(b)));
    for ((points, name), panel) in curves.iter().zip(POLICIES).zip(canvas.split_evenly((2, 2))) {
        let mut chart = ChartBuilder::on(&panel)
            .caption(name, ("Arial", 20).into_font().style(FontStyle::Bold))
            .margin(12)
            .x_label_area_size(40)
            .y_label_area_size(56)
            .build_cartesian_2d(0.0..x * 1.08, 0.0..y * 1.08)
            .map_err(err)?;
        chart
            .configure_mesh()
            .light_line_style(figure::GRID_LINE)
            .bold_line_style(figure::GRID_LINE)
            .axis_style(figure::INK)
            .x_labels(6)
            .y_labels(5)
            .x_desc("offered requests/s")
            .y_desc("on-time requests/s")
            .draw()
            .map_err(err)?;
        chart
            .draw_series(LineSeries::new(
                points.iter().copied(),
                figure::LEAF.stroke_width(3),
            ))
            .map_err(err)?;
        chart
            .draw_series(
                points
                    .iter()
                    .map(|&pt| Circle::new(pt, 4, figure::INK.filled())),
            )
            .map_err(err)?;
    }
    canvas.present().map_err(err)
}
