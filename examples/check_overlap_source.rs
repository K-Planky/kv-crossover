//! Source-queue overlap registration witness. No scoring, probe service or continuation.
#[path = "overlap_source/setup.rs"]
#[allow(
    dead_code,
    reason = "the setup-only entry point never builds an outcome feed"
)]
mod setup;

use std::io::Write;

fn run() -> Result<(), String> {
    if std::env::args_os().len() != 1 {
        return Err("usage: check_overlap_source (setup only; no arguments)".into());
    }
    let inputs = setup::load()?;
    let audit = serde_json::to_vec(&inputs.witnesses()?).map_err(|e| e.to_string())?;
    std::io::stdout()
        .lock()
        .write_all(&audit)
        .map_err(|e| e.to_string())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("source-queue study: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
