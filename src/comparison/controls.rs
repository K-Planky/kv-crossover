//! One-factor controls at original trace speed. Reuse the primary stream and scorer.
use super::*;
use kv_crossover::workload::Arrival;

pub(super) fn run(
    arrivals: &[(u64, Arrival)],
    profile: &Profile,
    out: &Path,
    stem: &str,
    rate: NonZeroU64,
    kv_bytes: u64,
) -> Result<(), String> {
    let out = out.join("controls");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for control in ["unique", "ample", "delayed"] {
        let mut stream = arrivals.to_vec();
        if control == "unique" {
            for (_, a) in &mut stream {
                a.request.make_prefix_unique(a.id);
            }
        }
        let rate = if control == "ample" {
            rate.checked_mul(NonZeroU64::new(16).unwrap())
                .ok_or("ample bandwidth overflow")?
        } else {
            rate
        };
        let delay = if control == "delayed" { 100_000_000 } else { 0 };
        for policy in ["nominal", "aware"] {
            let replay = Replay::with_report_delay(stream.clone(), rate, profile, kv_bytes, delay)?;
            let path = out.join(format!("{stem}-{control}-{policy}.csv"));
            let ledger = Ledger::drain(replay, |_, view| choose(policy, view, profile))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            ledger
                .write_csv(fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}
