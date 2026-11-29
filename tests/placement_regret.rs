use serde_json::{Value, json};
use std::process::Command;

#[test]
fn registered_sample_keeps_the_first_eligible_arrival_and_all_its_branches() {
    let output = Command::new(env!("CARGO_BIN_EXE_kv-crossover"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "run-placement-regret",
            "--config",
            "experiments/followup-v1.toml",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let audit: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(audit["schema"], "kv-crossover/placement-regret-v1");
    let samples = audit["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 6);
    for (sample, (trace, block, offered, id, reference, a_ns, b_ns, net)) in samples.iter().zip([
        (
            "conversation",
            1,
            84,
            993,
            1,
            704_405_177u64,
            653_425_376u64,
            -1,
        ),
        (
            "conversation",
            11,
            119,
            4783,
            0,
            841_237_518,
            837_352_363,
            4,
        ),
        ("conversation", 21, 118, 9043, 1, 96_555_613, 95_668_222, 5),
        ("toolagent", 1, 249, 1947, 1, 118_040_425, 81_326_927, 0),
        (
            "toolagent",
            11,
            324,
            9535,
            1,
            6_112_138_039,
            3_518_198_696,
            -7,
        ),
        (
            "toolagent",
            21,
            346,
            17864,
            0,
            3_718_245_977,
            3_631_364_937,
            -10,
        ),
    ]) {
        assert_eq!(sample["trace"], trace);
        assert_eq!(sample["reset_block"], block);
        assert_eq!(sample["measured_offered"], offered);
        assert_eq!(sample["scanned_id_and_placement_count"], json!([[id, 2]]));
        let c = &sample["case"];
        assert_eq!(c["request_id"], id);
        assert_eq!(c["reference_candidate_index"], reference);
        assert_eq!(c["forced_reference_matches"], true);
        let branches = c["branches"].as_array().unwrap();
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0]["evaluation"]["observed_ttft_ns"], a_ns);
        assert_eq!(branches[1]["evaluation"]["observed_ttft_ns"], b_ns);
        assert_eq!(branches[reference]["evaluation"], c["reference"]);
        let other = &branches[1 - reference];
        assert_eq!(other["measured_other_on_time"]["net"], net);
        assert_eq!(
            other["active_on_time"],
            json!({"gained_ids": [], "lost_ids": [], "net": 0})
        );
        assert_eq!(c["first_tokens"]["fastest_candidate_indices"], json!([1]));
        assert_eq!(c["first_tokens"]["no_token_candidate_indices"], json!([]));
        let regret = [a_ns - b_ns, 0][reference];
        assert_eq!(c["reference_regret_ns"], regret);
        let rankings = c["rankings"].as_array().unwrap();
        assert_eq!(rankings.len(), 8);
        for r in rankings {
            assert_eq!(r["best_first"][0]["candidate_index"], reference);
            assert_eq!(r["chosen_regret_ns"], regret);
        }
    }
}
