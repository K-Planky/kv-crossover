use serde_json::{Value, json};
use std::{collections::BTreeSet, process::Command};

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

#[test]
fn designed_matrix_executes_every_arm_and_keeps_physical_join_separate() {
    let output = Command::new(env!("CARGO_BIN_EXE_kv-crossover"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["run-designed", "--config", "experiments/followup-v1.toml"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let runs = data["runs"].as_array().unwrap();
    let keys: BTreeSet<_> = runs
        .iter()
        .map(|r| {
            (
                r["seed"].as_u64().unwrap(),
                r["link_bytes_per_second"].as_u64().unwrap(),
                r["traffic"].as_str().unwrap(),
                r["policy"]["menu"].as_str().unwrap(),
                r["policy"]["compute"].as_str().unwrap(),
                r["policy"]["link"].as_str().unwrap(),
            )
        })
        .collect();
    let mut expected = BTreeSet::new();
    for seed in [11, 23, 47] {
        for rate in [536_870_912, 1_073_741_824, 2_147_483_648, 13_421_772_800] {
            for traffic in ["no-injection", "independent", "joinable"] {
                for menu in ["longest", "budgeted"] {
                    for compute in ["serial", "scheduler-aware"] {
                        for link in ["nominal", "aware"] {
                            expected.insert((seed, rate, traffic, menu, compute, link));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(runs.len(), expected.len());
    assert_eq!(keys, expected);
    let case = |rate: u64, traffic, link| {
        runs.iter()
            .find(|r| {
                r["seed"] == 11
                    && r["link_bytes_per_second"] == rate
                    && r["traffic"] == traffic
                    && r["policy"] == json!({"menu":"longest", "compute":"serial", "link":link})
            })
            .unwrap()
    };
    let join = case(13_421_772_800, "joinable", "aware");
    for d in &join["decisions"].as_array().unwrap()[..2] {
        assert_eq!(d["joined_batches"], 1);
        assert_eq!(d["new_copy_bytes"], 0);
    }
    let family_receipts: Vec<_> = join["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r[2][0] == 101)
        .collect();
    assert_eq!(family_receipts.len(), 12);
    assert!(
        family_receipts
            .iter()
            .all(|r| r[0] == 5_060_000_000u64 && r[1] == "B")
    );
    let nominal = case(1_073_741_824, "independent", "nominal");
    let aware = case(1_073_741_824, "independent", "aware");
    assert_eq!(nominal["decisions"][0]["new_copy_bytes"], 805_306_368);
    assert_eq!(
        aware["decisions"][0]["placement"],
        json!(["B", {"kind":"recompute"}])
    );
}
