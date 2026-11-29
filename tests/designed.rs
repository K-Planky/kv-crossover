use serde_json::{Value, json};
use std::process::Command;

#[test]
fn designed_setup_checks_repeat_and_match_the_baseline_rate_receipts() {
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_kv-crossover"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["check-designed", "--config", "experiments/followup-v1.toml"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let bytes = run();
    assert_eq!(bytes, run());
    let rows: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(rows.len(), 36);
    assert!(rows.iter().all(
        |r| r["initial_state_sha256"] == rows[0]["initial_state_sha256"]
            && r["offered_id_tick_ns"] == rows[0]["offered_id_tick_ns"]
    ));
    let baseline: Vec<_> = rows
        .iter()
        .filter(|r| r["seed"] == 11 && r["link_bytes_per_second"] == 13_421_772_800u64)
        .collect();
    assert_eq!(baseline.len(), 3);
    for (r, (traffic, time, injected, routed)) in baseline.into_iter().zip([
        ("no-injection", 5_060_000_000u64, 0, 805_306_368),
        ("independent", 5_120_000_000, 805_306_368, 805_306_368),
        ("joinable", 5_060_000_000, 805_306_368, 0),
    ]) {
        assert_eq!(r["traffic"], traffic);
        assert_eq!(r["probe_receipt_ns"], time);
        assert_eq!(r["injected_delivered_bytes"], injected);
        assert_eq!(r["routed_delivered_bytes"], routed);
        assert_eq!(r["measured_id_tick_ns"][0], json!([8, 5_000_000_000u64]));
        assert_eq!(r["measured_id_tick_ns"][8], json!([16, 6_025_000_000u64]));
        assert_eq!(r["decisions"][1]["joined_batches"], 1);
        assert_eq!(r["decisions"][1]["new_copy_bytes"], 0);
    }
}
