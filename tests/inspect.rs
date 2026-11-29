use serde_json::{Value, json};
use std::process::{Command, Output};

fn inspect(
    trace: &str,
    window: &str,
    load: &str,
    policy: &str,
    id: &str,
    extra: &[&str],
) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kv-crossover"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "inspect",
            "--config",
            "experiments/paper.toml",
            "--trace",
            trace,
            "--window-start-ms",
            window,
            "--load",
            load,
            "--policy",
            policy,
            "--request-id",
            id,
        ])
        .args(extra)
        .output()
        .unwrap()
}

fn data(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn toolagent_branches_share_the_nominal_history_but_wait_is_fastest() {
    let j = data(inspect("toolagent", "120000", "1", "nominal", "1076", &[]));
    assert_eq!(j["replay_arrival_ns"], 89_999_000_000u64);
    assert_eq!(j["local_prefix_tokens"], json!({"A": 6144, "B": 7168}));
    assert_eq!(
        j["active_batches"],
        json!([{"destination": "B", "blocks": 2, "remaining_bytes": 134217728}])
    );
    assert_eq!(j["reference_candidate_index"], 2);
    assert_eq!(j["forced_reference_matches"], true);
    assert_eq!(j["fastest_candidate_indices"], json!([3]));
    assert_eq!(j["measured_offered"], 325);
    assert_eq!(j["reference_on_time_count"], 133);
    let branches = j["branches"].as_array().unwrap();
    assert_eq!(branches.len(), 4);
    let times = &j["reference"]["neighbor_token_times_ns"]["935"];
    assert_eq!(times.as_array().unwrap().len(), 34);
    assert_eq!(times[1], 90_019_964_408u64);
    assert_eq!(times[2], 90_081_087_806u64);
    for (i, ((worker, cut, longest, predicted, actual), b)) in [
        ("A", 12, true, 20_924_732_207u64, 4_522_708_998u64),
        ("A", 13, false, 20_849_771_417, 4_599_236_951),
        ("A", 14, true, 20_773_987_577, 4_466_450_311),
        ("B", 14, true, 21_571_572_844, 1_662_062_188),
    ]
    .into_iter()
    .zip(branches)
    .enumerate()
    {
        let c = &j["candidates"][i];
        assert_eq!(c["nominal"]["placement"]["worker"], worker);
        assert_eq!(c["nominal"]["total_prefix_blocks"], cut);
        assert_eq!(c["nominal"]["placement"]["predicted_ttft_ns"], predicted);
        assert_eq!(c["in_longest_menu"], longest);
        assert_eq!(b["candidate_index"], i);
        assert_eq!(b["observed_ttft_ns"], actual);
        assert_eq!(b["on_time"], false);
        assert_eq!(b["neighbor_token_times_ns"]["935"], *times);
        assert_eq!(b["on_time_count"], 133);
        assert_eq!(b["gained_on_time_ids"], json!([]));
        assert_eq!(b["lost_on_time_ids"], json!([]));
    }
    assert_eq!(j["reference"]["outcome"], branches[2]["outcome"]);
    assert_eq!(
        &branches[1]["receipts_after_arrival"].as_array().unwrap()[..2],
        &[
            json!({"time_ns": 90_009_000_000u64, "worker": "A", "blocks": 1}),
            json!({"time_ns": 90_014_000_000u64, "worker": "B", "blocks": 2}),
        ]
    );
    let single = data(inspect(
        "toolagent",
        "120000",
        "1",
        "nominal",
        "1076",
        &["--force-worker", "A", "--force-cut", "13"],
    ));
    assert_eq!(single["branches"], json!([branches[1]]));
    assert_eq!(single["forced_reference_matches"], true);
}

#[test]
fn inspect_is_keyed_to_the_requested_trace_window_load_policy_and_id() {
    let j = data(inspect("conversation", "30000", "2", "local", "99", &[]));
    assert_eq!(j["trace"], "conversation");
    assert_eq!(j["request_id"], 99);
    assert_eq!(j["policy"], "local");
    assert_eq!(j["source_measurement_ms"], json!([30000, 90000]));
    assert_eq!(j["replay_arrival_ns"], 16_500_000_000u64);
    assert_eq!(j["forced_reference_matches"], true);
}

#[test]
fn invalid_requests_and_cuts_do_not_publish_branch_data() {
    for (trace, window, id, extra, diagnostic) in [
        ("toolagent", "30000", "1076", &[][..], "outside measurement"),
        (
            "conversation",
            "30000",
            "88",
            &[],
            "outside the qualified subset",
        ),
        ("toolagent", "120000", "0", &[], "not a source line"),
        (
            "toolagent",
            "120000",
            "1076",
            &["--force-worker", "B", "--force-cut", "13"],
            "infeasible forced placement",
        ),
    ] {
        let out = inspect(trace, window, "1", "nominal", id, extra);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(diagnostic));
    }
}
