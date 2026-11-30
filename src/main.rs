mod audit;
mod comparison;
mod figure;

use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use kv_crossover::{
    TraceRequest,
    replay::{WorkerId, prefix_oracle},
    reusable_tokens,
    router::{Action, CopyForecast, CopyMenu, earliest},
};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Match an arriving prompt against a resident prompt (two JSONL lines, resident first).
    Prefix { path: PathBuf },
    /// Generate the controlled crossover map and paired workload comparisons.
    Reproduce {
        #[arg(long)]
        config: PathBuf,
    },
    /// Verify the follow-up registration and emit opportunity rows on original-window fixtures only.
    CheckFollowup {
        #[arg(long)]
        config: PathBuf,
    },
    /// Run the registered held-out 1× reset and continuous replication; emit audit JSON.
    RunFollowup {
        #[arg(long)]
        config: PathBuf,
    },
    /// Run the registered continuous 1× trace policy matrix; emit audit JSON.
    RunTraceMatrix {
        #[arg(long)]
        config: PathBuf,
    },
    /// Benchmark scoring on common trace snapshots (release only); emit audit JSON.
    BenchScoring {
        #[arg(long)]
        config: PathBuf,
    },
    /// Force every feasible cut at each registered reset-sample arrival; emit audit JSON.
    RunPlacementRegret {
        #[arg(long)]
        config: PathBuf,
    },
    /// Verify the registered designed workload with fixed witness placements; emit JSON.
    CheckDesigned {
        #[arg(long)]
        config: PathBuf,
    },
    /// Run the full registered synthetic policy matrix through drain; emit audit JSON.
    RunDesigned {
        #[arg(long)]
        config: PathBuf,
    },
    /// Force feasible placements at one measured arrival; emit branch data as JSON.
    Inspect(comparison::inspect::Args),
    /// Measure or score the synthetic four-block fixture; emit CSV to stdout.
    PrefixOracle {
        /// Force a single cut (0–4); omit to run all five cuts from fresh state.
        #[arg(long)]
        cut: Option<usize>,
        /// Log predicted alternatives and choices for both menus and link forecasts.
        #[arg(long, conflicts_with = "cut")]
        scores: bool,
        /// Include the already-running request 2's token time relative to the probe.
        #[arg(long, conflicts_with = "scores")]
        with_neighbor: bool,
    },
    /// Verify both pinned workloads and summarize input plus output lengths.
    Audit {
        #[arg(long)]
        config: PathBuf,
    },
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Reproduce { config } => reproduce(&config),
        Command::CheckFollowup { config } => comparison::followup::check(&config),
        Command::RunFollowup { config } => comparison::followup::replication::run(&config),
        Command::RunTraceMatrix { config } => comparison::followup::matrix::run(&config),
        Command::BenchScoring { config } => comparison::followup::scoring::run(&config),
        Command::RunPlacementRegret { config } => comparison::followup::regret::run(&config),
        Command::CheckDesigned { config } => comparison::designed::check(&config),
        Command::RunDesigned { config } => comparison::designed::matrix::run(&config),
        Command::Inspect(args) => comparison::inspect::run(args),
        Command::PrefixOracle { scores: true, .. } => log_prefix_scores(),
        Command::PrefixOracle {
            cut, with_neighbor, ..
        } => run_prefix_oracle(cut, with_neighbor),
        Command::Audit { config } => audit::run(&config),
        Command::Prefix { path } => prefix(path),
    }
}

fn run_prefix_oracle(cut: Option<usize>, with_neighbor: bool) -> Result<(), String> {
    let cuts = cut.map_or(0..=prefix_oracle::SHARED_BLOCKS, |k| k..=k);
    let rows = cuts
        .map(|k| Ok((k, prefix_oracle::measure(k)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let suffix = if with_neighbor {
        ",neighbor_2_offset_ns"
    } else {
        ""
    };
    println!("prefix_blocks,ttft_ns,delivered_bytes{suffix}");
    for (k, row) in rows {
        print!("{k},{},{}", row.ttft_ns, row.delivered_bytes);
        if with_neighbor {
            print!(",{}", row.neighbor_2_offset_ns);
        }
        println!();
    }
    Ok(())
}

fn log_prefix_scores() -> Result<(), String> {
    let nominal = prefix_oracle::score_menus(CopyForecast::Nominal)?;
    let aware = prefix_oracle::score_menus(CopyForecast::ContentionAware)?;
    let write = || -> csv::Result<()> {
        let mut csv = csv::Writer::from_writer(std::io::stdout().lock());
        csv.write_record([
            "link_forecast",
            "menu",
            "worker",
            "action",
            "total_prefix_blocks",
            "new_copy_bytes",
            "joined_batch_count",
            "joined_remaining_bytes",
            "predicted_backlog_ns",
            "predicted_blocks_ready_ns",
            "predicted_ttft_ns",
            "selected",
        ])?;
        for (forecast, menus) in [("nominal", nominal), ("aware", aware)] {
            for (menu, scores) in menus {
                let menu = match menu {
                    CopyMenu::Longest => "longest",
                    CopyMenu::Budgeted => "budgeted",
                };
                let winner = earliest(&scores);
                for s in &scores {
                    let worker = match s.placement.worker {
                        WorkerId::A => "A",
                        WorkerId::B => "B",
                    };
                    let action = match s.action {
                        Action::Wait => "wait",
                        Action::Recompute => "recompute",
                        Action::Transfer { .. } => "transfer",
                    };
                    csv.serialize((
                        forecast,
                        menu,
                        worker,
                        action,
                        s.total_prefix_blocks,
                        s.new_copy_bytes,
                        s.joined_batch_count,
                        s.joined_remaining_bytes,
                        s.placement.predicted_backlog_ns,
                        s.predicted_blocks_ready_ns,
                        s.placement.predicted_ttft_ns,
                        winner == Some(s),
                    ))?;
                }
            }
        }
        Ok(csv.flush()?)
    };
    write().map_err(|e| format!("writing four-block scores: {e}"))
}

fn entry_type(path: &Path) -> Result<Option<fs::FileType>, String> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m.file_type())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

// A failed replay must not mix a fresh map with yesterday's ledgers.
fn reproduce(path: &Path) -> Result<(), String> {
    let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let config: comparison::Config =
        toml::from_str(&input).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let out = dir.join(&config.crossover.output_dir);
    let name = out
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("crossover.output_dir needs a directory name")?;
    let pending = out.with_file_name(format!("{name}.pending"));
    fs::create_dir_all(out.parent().unwrap()).map_err(|e| format!("{}: {e}", out.display()))?;
    let prior = entry_type(&out)?;
    if prior.is_some_and(|kind| !kind.is_dir() || !out.join("COMPLETE").is_file()) {
        return Err(format!(
            "move existing {} aside before reproducing; existing files unchanged",
            out.display()
        ));
    }
    fs::create_dir(&pending).map_err(|e| {
        format!(
            "{}: {e} (another run or interrupted attempt?)",
            pending.display()
        )
    })?;
    let generate = || {
        figure::run(&config.crossover, &pending)?;
        comparison::run(config, dir, &pending)?;
        fs::write(pending.join("COMPLETE"), "kv-crossover reproduce\n").map_err(|e| e.to_string())
    };
    if let Err(e) = generate() {
        fs::remove_dir_all(&pending)
            .map_err(|cleanup| format!("{e}; cleaning {}: {cleanup}", pending.display()))?;
        return Err(format!("{e}; no results published"));
    }
    if prior.is_some() {
        for i in 1.. {
            let previous = out.with_file_name(format!("{name}.previous-{i}"));
            if entry_type(&previous)?.is_none() {
                fs::rename(&out, &previous).map_err(|e| format!("{}: {e}", previous.display()))?;
                println!("Prior complete results: {}", previous.display());
                break;
            }
        }
    }
    fs::rename(&pending, &out)
        .map_err(|e| format!("publishing {} to {}: {e}", pending.display(), out.display()))?;
    println!("Complete results: {}", out.display());
    Ok(())
}

fn prefix(path: PathBuf) -> Result<(), String> {
    let input = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = input.lines();
    let mut record = |number| {
        let result = lines
            .next()
            .ok_or_else(|| "missing request".to_owned())
            .and_then(TraceRequest::parse_line);
        result.map_err(|e| format!("{}:{number}: {e}", path.display()))
    };
    let resident = record(1)?;
    let arriving = record(2)?;
    if lines.next().is_some() {
        return Err(format!(
            "{}:3: expected exactly two requests",
            path.display()
        ));
    }
    let reused = reusable_tokens(&resident, &arriving);
    println!(
        "reusable_tokens={reused} local_tokens={}",
        arriving.input_length - reused
    );
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
