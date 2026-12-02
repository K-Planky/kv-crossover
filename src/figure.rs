use kv_crossover::replay::crossover::measure;
use plotters::prelude::*;
use serde::Deserialize;
use std::{fmt::Write, fs, num::NonZeroU64, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub output_dir: std::path::PathBuf,
    backlog_ms: Vec<u32>,
    bandwidth_mib_s: Vec<u32>,
}
const NAMES: [&str; 3] = ["wait", "recompute", "transfer"];
const LABEL: [&str; 3] = ["W", "R", "T"];
const COLORS: [RGBColor; 3] = [
    RGBColor(213, 232, 240),
    RGBColor(245, 223, 206),
    RGBColor(211, 232, 162),
];

pub const INK: RGBColor = RGBColor(22, 24, 18);
pub const GRID_LINE: RGBColor = RGBColor(220, 224, 213);
pub const PLOT_BLUE: RGBColor = RGBColor(18, 92, 131);
pub const LEAF: RGBColor = RGBColor(67, 96, 20);
pub const ORANGE: RGBColor = RGBColor(162, 60, 19);

pub fn paper<DB: DrawingBackend>(
    area: &DrawingArea<DB, plotters::coord::Shift>,
) -> Result<(), DrawingAreaErrorKind<DB::ErrorType>> {
    let width = area.dim_in_pixel().0 as i32;
    area.fill(&WHITE)?;
    area.draw(&Rectangle::new([(0, 0), (width, 4)], INK.filled()))?;
    area.draw(&Rectangle::new(
        [(0, 0), (104, 4)],
        RGBColor(210, 243, 68).filled(),
    ))
}

pub fn run(grid: &Grid, dir: &Path) -> Result<(), String> {
    for (key, axis) in [
        ("backlog_ms", &grid.backlog_ms),
        ("bandwidth_mib_s", &grid.bandwidth_mib_s),
    ] {
        if !(1..=24).contains(&axis.len()) || axis.windows(2).any(|w| w[0] >= w[1]) {
            return Err(format!("crossover.{key}: expected 1–24 increasing values"));
        }
    }
    if grid.bandwidth_mib_s[0] == 0 {
        return Err("crossover.bandwidth_mib_s must be positive".into());
    }
    let mut svg = String::new();
    let mut csv = String::from(
        "competing_copy,a_backlog_ms,bandwidth_mib_s,wait_ns,recompute_ns,transfer_ns,winner\n",
    );
    render(grid, &mut svg, &mut csv)?;
    for (name, data) in [("crossover.csv", csv), ("crossover.svg", svg)] {
        let path = dir.join(name);
        fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn render(grid: &Grid, svg: &mut String, csv: &mut String) -> Result<(), String> {
    let label_width = |axis: &[u32]| 12 * axis.last().unwrap().to_string().len() as i32 + 12;
    let column = label_width(&grid.backlog_ms).max(54);
    let gutter = label_width(&grid.bandwidth_mib_s).max(58);
    let panel = (gutter + 32 + column * grid.backlog_ms.len() as i32).max(320);
    let width = (panel * 2 + 30).max(820);
    let height = 216 + 30 * grid.bandwidth_mib_s.len() as i32;
    let canvas = SVGBackend::with_string(svg, (width as u32, height as u32)).into_drawing_area();
    let err = |e| format!("render crossover: {e}");
    paper(&canvas).map_err(err)?;
    let label = |x, y, s: &str, size| {
        canvas
            .draw(&Text::new(
                s,
                (x, y),
                ("Arial", size).into_font().color(&INK),
            ))
            .map_err(err)
    };
    canvas
        .draw(&Text::new(
            "Earliest observed first token · controlled 768 MiB prefix",
            (16, 9),
            ("Arial", 24).into_font().style(FontStyle::Bold).color(&INK),
        ))
        .map_err(err)?;
    label(
        16,
        41,
        "B starts free. Prefix hit: 10 ms; cold compute: 100 ms. Columns: A backlog (ms); rows: bandwidth (MiB/s).",
        15,
    )?;
    for (panel_id, contested) in [false, true].into_iter().enumerate() {
        let left = 15 + panel_id as i32 * panel;
        label(
            left,
            74,
            if contested {
                "One independent 768 MiB copy"
            } else {
                "Idle link"
            },
            18,
        )?;
        for (i, backlog) in grid.backlog_ms.iter().enumerate() {
            label(
                left + gutter + 8 + column * i as i32,
                107,
                &backlog.to_string(),
                14,
            )?;
        }
        for (j, &bw) in grid.bandwidth_mib_s.iter().rev().enumerate() {
            let y = 132 + 30 * j as i32;
            label(left, y + 6, &bw.to_string(), 14)?;
            let rate = NonZeroU64::new(u64::from(bw) << 20).unwrap();
            for (i, &backlog) in grid.backlog_ms.iter().enumerate() {
                let times = measure(backlog, rate, contested)?;
                let (winner, _) = times.iter().enumerate().min_by_key(|(_, t)| *t).unwrap();
                let [w, r, t] = times;
                writeln!(
                    csv,
                    "{contested},{backlog},{bw},{w},{r},{t},{}",
                    NAMES[winner]
                )
                .unwrap();
                let x = left + gutter + column * i as i32;
                canvas
                    .draw(&Rectangle::new(
                        [(x, y), (x + column - 2, y + 28)],
                        COLORS[winner].filled(),
                    ))
                    .map_err(err)?;
                label(x + 19, y + 5, LABEL[winner], 16)?;
            }
        }
    }
    label(
        16,
        height - 58,
        "W = wait at A     R = recompute at B     T = transfer to B",
        17,
    )?;
    label(
        16,
        height - 32,
        "Equal measured times: prefer no new copy, then worker A (W before R before T).",
        15,
    )?;
    canvas.present().map_err(err)
}
