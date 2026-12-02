//! A post-selected contested arrival, observed inside the ordinary four replays.
use super::*;
use kv_crossover::{
    replay::{Event, Phase},
    workload::Arrival,
};

pub(super) fn drain(
    replay: Replay<'_>,
    policy: &str,
    profile: &Profile,
    out: &Path,
    arrivals: &[(u64, Arrival)],
) -> Result<Ledger, String> {
    let &(center, _) = arrivals
        .iter()
        .find(|(_, a)| a.id.0 == 1076)
        .ok_or("burst: missing toolagent request 1076")?;
    let tied: std::collections::BTreeSet<_> = arrivals
        .iter()
        .filter(|(t, _)| *t == center)
        .map(|(_, a)| a.id)
        .collect();
    let mut events = String::from("time_ns,event,worker,request_id,quantity\n");
    let mut scores = String::from(
        "time_ns,request_id,forecast,worker,action,input_tokens,local_tokens,prefix_blocks,new_copy_bytes,active_copies,active_bytes,backlog_ns,blocks_ready_ns,ttft_ns,forecast_winner\n",
    );
    let mut marks = Vec::new();
    let ledger = Ledger::drain_observed(
        replay,
        |id, view| {
            if tied.contains(&id) {
                for forecast in [CopyForecast::Nominal, CopyForecast::ContentionAware] {
                    let candidates = view.action_scores(profile, Some(forecast))?;
                    let winner = earliest(&candidates);
                    for s in &candidates {
                        let w = s.placement.worker;
                        let (action, blocks) = match s.action {
                            Action::Wait => ("wait", 0),
                            Action::Recompute => ("recompute", 0),
                            Action::Transfer { prefix_blocks } => ("transfer", prefix_blocks),
                        };
                        let active_bytes: u128 = view
                            .transfers
                            .iter()
                            .map(|t| u128::from(t.remaining_bytes))
                            .sum();
                        writeln!(scores,
                            "{center},{},{forecast:?},{w:?},{action},{},{},{blocks},{},{},{active_bytes},{},{},{},{}",
                            id.0, view.input_tokens, view.workers[w as usize].cached_tokens,
                            s.new_copy_bytes, view.transfers.len(), s.placement.predicted_backlog_ns,
                            s.predicted_blocks_ready_ns, s.placement.predicted_ttft_ns, Some(s) == winner,
                        ).unwrap();
                    }
                }
            }
            choose(policy, view, profile)
        },
        |now, event| {
            let ms = (i128::from(now) - i128::from(center)) as f64 / 1e6;
            if !(-500.0..=5000.0).contains(&ms) {
                return;
            }
            let mut log = |kind: &str, worker: Option<WorkerId>, id: Option<usize>, n: usize| {
                let w = worker.map(|x| format!("{x:?}")).unwrap_or_default();
                writeln!(
                    events,
                    "{now},{kind},{w},{},{n}",
                    id.map(|i| i.to_string()).unwrap_or_default()
                )
                .unwrap();
                let lane = match id {
                    Some(935) => 1,
                    Some(1061) => 2,
                    Some(1076) => 3,
                    None if kind == "receive" => 4,
                    _ => return,
                };
                marks.push((ms, lane, kind.to_owned()));
            };
            match event {
                Event::Arrival(id) => log("arrival", None, Some(id.0), 1),
                Event::BlockReceived(w, _) => log("receive", Some(*w), None, 1),
                Event::WorkDone(w, Phase::Prefill { id, new_tokens }) => {
                    log("prefill", Some(*w), Some(id.0), *new_tokens)
                }
                Event::WorkDone(w, Phase::Decode(ids)) => {
                    for id in ids {
                        log("decode", Some(*w), Some(id.0), 1)
                    }
                }
                Event::DecodeCapacityFailure(w, id) => log("failure", Some(*w), Some(id.0), 1),
            }
        },
    )?;
    save(out.join(format!("burst-{policy}-events.csv")), events)?;
    save(out.join(format!("burst-{policy}-scores.csv")), scores)?;
    plot_timeline(out, policy, &marks)?;
    Ok(ledger)
}
fn plot_timeline(out: &Path, policy: &str, marks: &[(f64, i32, String)]) -> Result<(), String> {
    let path = out.join(format!("burst-{policy}.svg"));
    let err = |e| format!("{}: {e}", path.display());
    let root = SVGBackend::new(&path, (1000, 320)).into_drawing_area();
    figure::paper(&root).map_err(err)?;
    let mut c = ChartBuilder::on(&root)
        .caption(
            format!("Tool/agent at 1x: {policy}"),
            ("Arial", 23).into_font().style(FontStyle::Bold),
        )
        .margin(15)
        .x_label_area_size(60)
        .y_label_area_size(95)
        .build_cartesian_2d(-500f64..5000., 0..5)
        .map_err(err)?;
    c.configure_mesh()
        .light_line_style(figure::GRID_LINE)
        .bold_line_style(figure::GRID_LINE)
        .axis_style(figure::INK)
        .y_labels(6)
        .y_label_formatter(&|i| match i {
            1 => "ID 935",
            2 => "ID 1061",
            3 => "ID 1076",
            4 => "KV received",
            _ => "",
        }.into())
        .x_desc("ms from tied arrivals | black: arrival   orange: prefill chunk   blue: output token   green: received block")
        .draw()
        .map_err(err)?;
    c.draw_series(marks.iter().map(|(t, l, k)| {
        Circle::new(
            (*t, *l),
            3,
            match k.as_str() {
                "arrival" => figure::INK,
                "prefill" => figure::ORANGE,
                "decode" => figure::PLOT_BLUE,
                "receive" => figure::LEAF,
                _ => RED,
            }
            .filled(),
        )
    }))
    .map_err(err)?;
    root.present().map_err(err)
}
