#!/usr/bin/env python3
"""Build the standalone interactive KV-crossover web demo from verified replay data."""

from __future__ import annotations

import argparse
import base64
from bisect import bisect_left
import csv
from dataclasses import asdict, dataclass
import hashlib
from html import escape
import io
import itertools
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
DEMO_DIR = Path(__file__).resolve().parent
TEMPLATE_PATH = DEMO_DIR / "template.html"
SHOWCASE_PATH = DEMO_DIR / "index.html"

MIB = 1 << 20
GIB = 1 << 30
MS = 1_000_000
BLOCK_BYTES = 64 * MIB
BLOCK_TOKENS = 512
ZOOM_NS = 100 * MS
PHASE_CAP = 4096
USEFUL_GAIN_RPS = 0.1
TTFT_TARGET_NS = 1_000 * MS
TPOT_TARGET_NS = 100 * MS

PAPER_CONFIG = "experiments/paper.toml"
FOLLOWUP_CONFIG = "experiments/followup-v1.toml"
OVERLAP_CONFIG = "experiments/overlap-v1.toml"
OVERLAP_PROTOCOL = "experiments/overlap-v1.md"
OVERLAP_SOURCE_CONFIG = "experiments/overlap-source-v1.toml"
OVERLAP_SOURCE_PROTOCOL = "experiments/overlap-source-v1.md"
A100_PROFILE = "profiles/a100.csv"
CONV_TRACE = "data/mooncake/conversation_trace.jsonl"
TOOL_TRACE = "data/mooncake/toolagent_trace.jsonl"
PAIR_EXAMPLE = "examples/mooncake-pair.jsonl"

DISPLAY_FONT = "demo/fonts/barlow-semi-condensed-latin-800.woff2"
BODY_FONT_400 = "demo/fonts/go-latin-400.woff2"
BODY_FONT_500 = "demo/fonts/go-latin-500.woff2"
BODY_FONT_700 = "demo/fonts/go-latin-700.woff2"
MONO_FONT_400 = "demo/fonts/noto-sans-mono-latin-400.woff2"
MONO_FONT_700 = "demo/fonts/noto-sans-mono-latin-700.woff2"
FONT_LICENSE = "demo/fonts/OFL.txt"
BODY_FONT_LICENSE = "demo/fonts/GO-LICENSE.txt"
MONO_FONT_LICENSE = "demo/fonts/NOTO-OFL.txt"
EMBEDDED_FONT_ASSETS = (
    DISPLAY_FONT,
    BODY_FONT_400,
    BODY_FONT_500,
    BODY_FONT_700,
    MONO_FONT_400,
    MONO_FONT_700,
    FONT_LICENSE,
    BODY_FONT_LICENSE,
    MONO_FONT_LICENSE,
)

PINNED_SHA256 = {
    PAPER_CONFIG: "3a1544d0e3c3b8e96e63fa2687e6849a7a1bf226448d7038722f7974308c3352",
    FOLLOWUP_CONFIG: "e282f56e115927bb00eee1b0d4029aa54a002cc14eff0858a4caf4e0d8e6c466",
    OVERLAP_CONFIG: "a3148023195f63ad2ef019a273c7ddcef76a2a60b878dbf056e31be03015e5d0",
    OVERLAP_PROTOCOL: "31638113b57af5c756579f03f6bf574887ea8eb4bea134a64be330aefb1cef1c",
    OVERLAP_SOURCE_CONFIG: "2a920cb93575e9dee0dad3b357620211b382d77eaccf5b0576bdf121482110a1",
    OVERLAP_SOURCE_PROTOCOL: "86bc699427c1bcdff4bef296e139c3fea3acd0467680981dad15fbf4124c1f87",
    A100_PROFILE: "c06624ecb179468713ed9996744ab150396843f4e3deec8ef08cecd32428c10c",
    CONV_TRACE: "b8cbb061a85206d729d91cdc2981f43c9e0d99209dce588d3af5f7934408b9df",
    TOOL_TRACE: "48a2db1a13d3bc05e6330140c64f604ba366df20d3c9e128b5c35a01c1fa5f71",
    PAIR_EXAMPLE: "d68171d899081b5e1a09d0e84bb792c20e3c5655d57360453614d3d82125c7bb",
}

EXPECTED_SIMULATOR_FINGERPRINT = "a31ee1b23d500f436a678a7d4f1a983e5ee4ae1a4d4ca9621ae672d4b0181a0e"

EXPECTED_ARTIFACT_DIGESTS = {
    "paper": "ce57acdd5d8107f3978468314d17bd410dfb754ced7f782c368546d25ee282d9",
    "hand-measured.csv": "5350b0069207bf3b8ea429b2b3527c8382a15df4fbe5def5a0c0d95c28668319",
    "hand-scores.csv": "b41647b928f91f9a2a854437712c25995fcf1976122e8af29e03a179e20734bd",
    "inspect-1076.json": "0e5c74ba4386d29ae700915a8bfae9275280e139da6f87eadd532a5b85188f89",
    "designed.json": "fae988158ecb18aaa9450f27a29aa9df5f3b615625badd6c0ca774fe65fd77c4",
    "replication.json": "719fcd7c2a1bc5556bec3f628cc5012b05a27671cd578f2a471295f2bc8ef0d3",
    "trace-matrix.json": "2d1758a73a394c3e7a6ef9a0c2b19952d00532531d8b2d6298bcce90fd5e2bbd",
    "placement-regret.json": "d92b83e1a35951cf91a1c9cd855a62d88ae43fa49ea09595d24e07d521dc6577",
    "overlap-forced.json": "1f305f4b8b6bf216bf2334b97377fb3f2f2ddc6ed2d754bbffba7d88a035e4a2",
    "overlap-source-forced.json": "12a66583cdfcf486cbcdbf0d9b9e3cd861d92879b2f4e1823cda94760f57e266",
    "overlap-source-paired.json": "70b6785a256a03f281451269cd7ac56ccd62dfdbd4a3bd43c1200c0ee329f3ea",
}

CACHE_ARTIFACT_SPECS = (
    ("hand-measured.csv", "hand_measured"),
    ("hand-scores.csv", "hand_scores"),
    ("inspect-1076.json", "inspect_1076"),
    ("designed.json", "designed"),
    ("replication.json", "replication"),
    ("trace-matrix.json", "trace_matrix"),
    ("placement-regret.json", "placement_regret"),
    ("overlap-forced.json", "overlap_forced"),
    ("overlap-source-forced.json", "overlap_source_forced"),
    ("overlap-source-paired.json", "overlap_source_paired"),
)

INSPECT_ARGS = (
    "inspect",
    "--config",
    PAPER_CONFIG,
    "--trace",
    "toolagent",
    "--window-start-ms",
    "120000",
    "--load",
    "1",
    "--policy",
    "nominal",
    "--request-id",
    "1076",
)

TRACES = ("conversation", "toolagent")
PRIMARY_POLICIES = ("shortest", "local", "nominal", "aware")
REPLICATION_POLICIES = ("nominal", "aware")
REPLICATION_BLOCKS = [
    (b, b + 30_000, b + 90_000, b + 120_000)
    for b in range(300_000, 3_420_000, 120_000)
]
MATRIX_FACTORS = ("menu", "compute", "link")
MATRIX_LEVELS = (
    ("longest", "budgeted"),
    ("serial", "scheduler-aware"),
    ("nominal", "aware"),
)
MATRIX_POLICIES = list(itertools.product(*MATRIX_LEVELS))
MATRIX_REFERENCE = MATRIX_POLICIES[0]

DESIGNED_SEEDS = {11: (1, 2, 3), 23: (2, 3, 1), 47: (3, 1, 2)}
DESIGNED_RATES = (536870912, 1073741824, 2147483648, 13421772800)
DESIGNED_TRAFFIC = ("no-injection", "independent", "joinable")
DESIGNED_PROBE_NS = 5_000_000_000
DESIGNED_END_NS = 8_000_000_000
DESIGNED_SECONDS = 3.0
DESIGNED_MEASURED = range(8, 17)
DESIGNED_TICKS = [
    t * MS
    for t in (0, 1000, 2000, 3000, 4000, 4900, 4900, 5000, 5000, 5025, 5500, 5500, 5525, 6000, 6000, 6025)
]
DESIGNED_TOKENS = [1] * 5 + [64, 256] + [96, 64, 32] * 3


@dataclass(frozen=True)
class Event:
    kind: str
    offset_ns: int
    request_id: int
    worker: str = ""
    blocks: int | None = None


@dataclass(frozen=True)
class Branch:
    case: str
    config: str
    config_sha256: str
    request_id: int
    arrival_ns: int
    worker: str
    cut: int
    label: str
    suffix_tokens: int
    backlog_ns: int
    nominal_ready_ns: int
    aware_ready_ns: int
    nominal_ttft_ns: int
    aware_ttft_ns: int
    actual_ttft_ns: int
    new_bytes: int
    joined_bytes: int
    events: tuple[Event, ...]
    reference: bool = False
    status: str = ""
    tpot_ns: float | None = None
    on_time: bool | None = None
    cohort_on_time: int | None = None
    cohort_offered: int | None = None
    gained_ids: tuple[int, ...] = ()
    lost_ids: tuple[int, ...] = ()
    run_bytes: int | None = None

    @property
    def key(self) -> str:
        return f"{self.case}-{self.worker}-{self.cut}"


def require(ok: bool, detail: str) -> None:
    if not ok:
        raise ValueError(detail)


def assert_no_em_dash(text: str, label: str) -> None:
    if "\u2014" in text:
        raise ValueError(f"{label}: contains forbidden em dash (U+2014)")


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_pinned_inputs(root: Path = ROOT) -> list[dict[str, str]]:
    records = []
    for rel, expected in PINNED_SHA256.items():
        path = root / rel
        require(path.is_file(), f"missing pinned input: {rel}")
        actual = sha256_file(path)
        require(actual == expected, f"{rel}: SHA-256 mismatch (got {actual}, expected {expected})")
        records.append({"path": rel, "sha256": actual})
    return records


def _tracked_simulator_relpaths(root: Path = ROOT) -> list[str]:
    """Sorted POSIX paths for all simulator sources and pinned inputs (excluding demo UI files)."""
    tracked: list[str] = [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        *sorted(PINNED_SHA256.keys()),
    ]
    for folder in ("src", "examples"):
        base = root / folder
        if base.is_dir():
            for path in sorted(base.rglob("*.rs")):
                tracked.append(path.relative_to(root).as_posix())
    return sorted(set(tracked))


def compute_simulator_fingerprint(root: Path = ROOT) -> str:
    """Deterministic SHA-256 over simulator Rust sources, Cargo files, toolchain, and all 10 pinned inputs."""
    h = hashlib.sha256()
    for rel in _tracked_simulator_relpaths(root):
        path = root / rel
        require(path.is_file(), f"missing simulator fingerprint input: {rel}")
        digest = sha256_file(path)
        h.update(f"{rel}:{digest}\n".encode("utf-8"))
    return h.hexdigest()


def compute_source_fingerprint(root: Path = ROOT) -> str:
    """Deterministic SHA-256 over consumed pinned inputs, Rust sources, and demo builder/template."""
    tracked = sorted(set(_tracked_simulator_relpaths(root) + ["demo/build.py", "demo/template.html", *EMBEDDED_FONT_ASSETS]))
    h = hashlib.sha256()
    for rel in tracked:
        path = root / rel
        require(path.is_file(), f"missing fingerprint input: {rel}")
        digest = sha256_file(path)
        h.update(f"{rel}:{digest}\n".encode("utf-8"))
    return h.hexdigest()


def compute_build_fingerprint(root: Path = ROOT) -> str:
    """Alias for compute_source_fingerprint kept for compatibility."""
    return compute_source_fingerprint(root)


def required_paper_relpaths(paper_cfg: dict[str, object]) -> list[str]:
    """Deterministic sorted list of all required primary CSVs plus the COMPLETE marker."""
    protocol = paper_cfg["protocol"]
    windows_ms = protocol["measurement_windows_ms"]
    loads = [float(x) for x in protocol["offered_load_multipliers"]]
    rels = ["COMPLETE", "crossover.csv", "windows.csv", "deltas.csv", "pooled.csv"]
    for trace in TRACES:
        for load in loads:
            load_key = f"{load:g}"
            for start, _ in windows_ms:
                for policy in PRIMARY_POLICIES:
                    rels.append(f"{trace}-{load_key}-{start}-{policy}.csv")
        for start, _ in windows_ms:
            for control in ("unique", "ample", "delayed"):
                for policy in ("nominal", "aware"):
                    rels.append(f"controls/{trace}-1-{start}-{control}-{policy}.csv")
    return sorted(set(rels))


def compute_paper_tree_digest(paper_dir: Path, paper_cfg: dict[str, object]) -> str:
    """Deterministic SHA-256 over all required primary CSVs and COMPLETE marker in paper_dir."""
    h = hashlib.sha256()
    for rel in required_paper_relpaths(paper_cfg):
        path = paper_dir / rel
        require(path.is_file(), f"{paper_dir}: missing required primary artifact {rel}")
        digest = sha256_file(path)
        h.update(f"{rel}:{digest}\n".encode("utf-8"))
    return h.hexdigest()


def verify_simulator_fingerprint_for_reuse(root: Path, mode_flag: str) -> str:
    actual = compute_simulator_fingerprint(root)
    require(
        actual == EXPECTED_SIMULATOR_FINGERPRINT,
        f"{mode_flag} refused: simulator_fingerprint mismatch (got {actual}, expected {EXPECTED_SIMULATOR_FINGERPRINT}). "
        f"Simulator sources or pinned inputs differ from the verified manifest; run live without --from-cache or --paper-dir.",
    )
    return actual


def verify_paper_dir_digest(paper_dir: Path, paper_cfg: dict[str, object], mode_flag: str) -> str:
    actual = compute_paper_tree_digest(paper_dir, paper_cfg)
    expected = EXPECTED_ARTIFACT_DIGESTS["paper"]
    require(
        actual == expected,
        f"{mode_flag} refused: artifact 'paper' tree SHA-256 mismatch (got {actual}, expected {expected}). "
        f"Cached primary directory was modified or built from different inputs; run live without --from-cache or --paper-dir.",
    )
    return actual


def verify_cached_artifacts(raw: dict[str, object], paper_cfg: dict[str, object]) -> None:
    verify_paper_dir_digest(raw["paper_dir"], paper_cfg, "--from-cache")
    for logical_name, raw_key in CACHE_ARTIFACT_SPECS:
        actual = sha256_bytes(str(raw[raw_key]).encode("utf-8"))
        expected = EXPECTED_ARTIFACT_DIGESTS[logical_name]
        require(
            actual == expected,
            f"--from-cache refused: cached artifact '{logical_name}' SHA-256 mismatch (got {actual}, expected {expected}). "
            f"Artifact was tampered with or stale; run live without --from-cache.",
        )


def compute_data_fingerprint(evidence: dict[str, object], consumed_digests: dict[str, str]) -> str:
    """Deterministic SHA-256 over canonical extracted evidence JSON and consumed audit file digests."""
    h = hashlib.sha256()
    canonical = json.dumps(evidence, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    h.update(b"evidence:")
    h.update(canonical)
    h.update(b"\n")
    for logical_name in sorted(consumed_digests):
        h.update(f"artifact:{logical_name}:{consumed_digests[logical_name]}\n".encode("utf-8"))
    return h.hexdigest()


def run_command(*args: str, cwd: Path = ROOT) -> str:
    return subprocess.run(
        args,
        cwd=cwd,
        check=True,
        stdout=subprocess.PIPE,
    ).stdout.decode("utf-8")


def ms_str(ns: float) -> str:
    return f"{ns / MS:,.3f}"


def p95_nearest(values: list[float]) -> float | None:
    if not values:
        return None
    s = sorted(values)
    idx = (95 * len(s) + 99) // 100 - 1
    return s[idx]


def percentiles_ms(values_ns: list[float]) -> dict[str, float | int | None]:
    if not values_ns:
        return {"n": 0, "median_ms": None, "p95_ms": None}
    s = sorted(values_ns)
    return {
        "n": len(s),
        "median_ms": statistics.median(s) / MS,
        "p95_ms": s[math.ceil(0.95 * len(s)) - 1] / MS,
    }


def csv_text(rows: list[dict[str, object]]) -> str:
    out = io.StringIO(newline="")
    writer = csv.DictWriter(out, fieldnames=list(rows[0].keys()), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return out.getvalue()


# ---------------------------------------------------------------------------
# Hand fixture and Request 1076 parsers (preserving all microscope audits)
# ---------------------------------------------------------------------------

def hand_branches(raw_measured: str, raw_scores: str) -> tuple[list[Branch], dict[str, int]]:
    measured = list(csv.DictReader(io.StringIO(raw_measured)))
    cuts = [int(r["prefix_blocks"]) for r in measured]
    all_scores = list(csv.DictReader(io.StringIO(raw_scores)))
    forecasts = [r for r in all_scores if r["worker"] == "B" and r["menu"] == "budgeted"]
    by_score = {(r["link_forecast"], int(r["total_prefix_blocks"])): r for r in forecasts}
    require(
        cuts == list(range(5))
        and len(forecasts) == 10
        and set(by_score) == {(f, k) for f in ("nominal", "aware") for k in cuts},
        "hand fixture needs one measured row and both forecasts for each B cut 0 to 4",
    )
    a_scores = [r for r in all_scores if r["worker"] == "A" and r["menu"] == "budgeted" and r["link_forecast"] == "nominal"]
    require(len(a_scores) == 1, "hand fixture needs one worker A budgeted score row")
    a_wait_info = {
        "total_prefix_blocks": int(a_scores[0]["total_prefix_blocks"]),
        "predicted_backlog_ns": int(a_scores[0]["predicted_backlog_ns"]),
        "predicted_ttft_ns": int(a_scores[0]["predicted_ttft_ns"]),
    }
    branches: list[Branch] = []
    for k, row in zip(cuts, measured, strict=True):
        actual, delivered, neighbor = (
            int(row[f]) for f in ("ttft_ns", "delivered_bytes", "neighbor_2_offset_ns")
        )
        nominal, aware = (by_score[f, k] for f in ("nominal", "aware"))
        require(
            actual == (max(40, 20 * k) + 10 * (4 - k) + 10) * MS
            and neighbor == 40 * MS
            and delivered == k * BLOCK_BYTES,
            f"hand B/{k}: forced work disagrees with the hand check",
        )
        require(
            nominal["predicted_backlog_ns"] == aware["predicted_backlog_ns"],
            f"hand B/{k}: forecasts are not from the same queue estimate",
        )
        for score in (nominal, aware):
            require(
                int(score["new_copy_bytes"]) == delivered
                and int(score["joined_remaining_bytes"]) == 0
                and int(score["predicted_blocks_ready_ns"]) == 20 * k * MS,
                f"hand B/{k}: score and physical work disagree",
            )
        branches.append(
            Branch(
                "hand",
                "compiled prefix-oracle fixture",
                "",
                3,
                2 * MS,
                "B",
                k,
                f"B/{k} · {'recompute' if k == 0 else f'copy {k}'}",
                2176 - k * BLOCK_TOKENS,
                int(nominal["predicted_backlog_ns"]),
                int(nominal["predicted_blocks_ready_ns"]),
                int(aware["predicted_blocks_ready_ns"]),
                int(nominal["predicted_ttft_ns"]),
                int(aware["predicted_ttft_ns"]),
                actual,
                delivered,
                0,
                (Event("neighbor_token", neighbor, 2, "B"), Event("first_token", actual, 3, "B")),
            )
        )
    return branches, a_wait_info


def trace_branches(raw: str) -> tuple[list[Branch], list[bool]]:
    run = json.loads(raw)
    require(
        run["schema"] == "kv-crossover/inspect-v1"
        and run["trace"] == "toolagent"
        and run["policy"] == "nominal"
        and run["load"] == 1
        and run["request_id"] == 1076
        and run["config_sha256"] == PINNED_SHA256[PAPER_CONFIG]
        and run["source_measurement_ms"] == [120000, 180000]
        and run["targets_ns"] == {"ttft": TTFT_TARGET_NS, "tpot": TPOT_TARGET_NS},
        "trace fixture needs the checked 1x nominal tool/agent 1076 reset window",
    )
    arrival = run["replay_arrival_ns"]
    require(
        run["source_arrival_ms"] == 179999
        and arrival == 89999 * MS
        and run["block_tokens"] == BLOCK_TOKENS
        and run["bytes_per_block"] == BLOCK_BYTES
        and run["input_tokens"] == 7173
        and run["local_prefix_tokens"] == {"A": 6144, "B": 7168}
        and run["active_batches"] == [{"destination": "B", "blocks": 2, "remaining_bytes": 128 * MIB}],
        "trace fixture: expected the 1076 prefix and the two independent blocks started by 1061 on B",
    )
    candidates, measured = run["candidates"], run["branches"]
    require(
        run["forced_reference_matches"] is True
        and len(candidates) == 4
        and sorted(b["candidate_index"] for b in measured) == list(range(4)),
        "trace fixture needs every measured candidate and a matching forced reference",
    )
    ref = run["reference_candidate_index"]
    require(type(ref) is int and 0 <= ref < 4, "trace fixture: missing reference candidate")
    offered = run["measured_offered"]
    require(offered == 325, "trace fixture: expected 325 qualified arrivals in the measured cohort")
    branches: list[Branch] = []
    in_longest: list[bool] = []
    for b in measured:
        idx = b["candidate_index"]
        candidate = candidates[idx]
        in_longest.append(bool(candidate["in_longest_menu"]))
        n, a = candidate["nominal"], candidate["aware"]
        p, q = n["placement"], a["placement"]
        worker, k = p["worker"], n["total_prefix_blocks"]
        label = f"trace {worker}/{k}"
        require(
            n["action"] == a["action"]
            and k == a["total_prefix_blocks"]
            and worker == q["worker"]
            and p["predicted_backlog_ns"] == q["predicted_backlog_ns"]
            and n["joined_remaining_bytes"] == a["joined_remaining_bytes"] == 0
            and n["new_copy_bytes"] == a["new_copy_bytes"],
            f"{label}: mismatched forecasts",
        )
        out = b["outcome"]
        require(
            out["arrival_ns"] == arrival
            and out["placement"] == [worker, n["action"]]
            and out["first_ns"] is not None
            and out["last_ns"] is not None,
            f"{label}: missing token or placement disagrees with the measured branch",
        )
        first, last = out["first_ns"] - arrival, out["last_ns"] - arrival
        require(
            first == b["observed_ttft_ns"] and 0 < first <= last and out["emitted"] >= 2,
            f"{label}: inconsistent focal token ticks",
        )
        expected_on_time = (
            out["status"] == "completed"
            and first <= TTFT_TARGET_NS
            and (last - first) <= (out["emitted"] - 1) * TPOT_TARGET_NS
        )
        require(
            type(b["on_time"]) is bool and b["on_time"] == expected_on_time,
            f"{label}: on_time flag {b['on_time']!r} disagrees with focal status/TTFT/TPOT ({expected_on_time!r})",
        )
        neighbor = [t - arrival for t in b["neighbor_token_times_ns"]["935"]]
        require(
            len(neighbor) >= 3
            and neighbor[0] < 0 <= neighbor[1] < neighbor[2] <= ZOOM_NS
            and all(t < u for t, u in zip(neighbor, neighbor[1:])),
            f"{label}: missing or invalid neighbor token series at decision",
        )
        near = [r for r in b["receipts_after_arrival"] if 0 <= r["time_ns"] - arrival <= ZOOM_NS]
        new = n["new_copy_bytes"]
        require(
            sum(r["blocks"] for r in near if r["worker"] == "B") == 2
            and sum(r["blocks"] for r in near if r["worker"] == "A") * BLOCK_BYTES == new
            and len(near) == 1 + (new > 0)
            and (not new or worker == "A"),
            f"{label}: zoom receipts do not reconcile to the two decision-time batches",
        )
        kind = n["action"]["kind"]
        action = {
            "wait": "wait locally",
            "recompute": "recompute suffix",
            "transfer": f"copy {new // BLOCK_BYTES}",
        }[kind]
        gain, loss = tuple(b["gained_on_time_ids"]), tuple(b["lost_on_time_ids"])
        require(
            0 <= b["on_time_count"] <= offered
            and b["on_time_count"] == run["reference_on_time_count"] + len(gain) - len(loss),
            f"{label}: measured on-time totals disagree with gained and lost IDs",
        )
        if idx == ref:
            require(
                all(b[f] == value for f, value in run["reference"].items()) and not (gain or loss),
                f"{label}: reference and forced reference differ",
            )
        events = [Event("first_token", first, 1076, worker), Event("last_token", last, 1076, worker)]
        events += [Event("neighbor_token", t, 935) for t in neighbor]
        events += [
            Event("receipt", r["time_ns"] - arrival, 1061 if r["worker"] == "B" else 1076, r["worker"], r["blocks"])
            for r in near
        ]
        if new:
            require(
                all(0 < score["predicted_blocks_ready_ns"] <= ZOOM_NS for score in (n, a)),
                f"{label}: forecast readiness is outside the decision zoom",
            )
            events += [
                Event(f"{f}_ready", score["predicted_blocks_ready_ns"], 1076, worker)
                for f, score in [("nominal", n), ("aware", a)]
            ]
        branches.append(
            Branch(
                "trace",
                PAPER_CONFIG,
                PINNED_SHA256[PAPER_CONFIG],
                1076,
                arrival,
                worker,
                k,
                f"{worker}/{k} · {action}",
                run["input_tokens"] - k * BLOCK_TOKENS,
                p["predicted_backlog_ns"],
                n["predicted_blocks_ready_ns"],
                a["predicted_blocks_ready_ns"],
                p["predicted_ttft_ns"],
                q["predicted_ttft_ns"],
                first,
                new,
                n["joined_remaining_bytes"],
                tuple(events),
                idx == ref,
                out["status"],
                (last - first) / (out["emitted"] - 1),
                b["on_time"],
                b["on_time_count"],
                offered,
                gain,
                loss,
                b["run_delivered_bytes"],
            )
        )
    require(
        [(b.worker, b.cut) for b in branches] == [("A", 12), ("A", 13), ("A", 14), ("B", 14)],
        "trace fixture: expected distinct measured cuts A/12, A/13, A/14 and B/14",
    )
    return branches, in_longest


# ---------------------------------------------------------------------------
# Trace source & qualification loader
# ---------------------------------------------------------------------------

def load_trace_sources(root: Path) -> tuple[dict[str, dict[int, tuple[int, int]]], dict[str, dict[str, object]]]:
    arrivals_by_trace: dict[str, dict[int, tuple[int, int]]] = {}
    qualification: dict[str, dict[str, object]] = {}
    for trace, rel in (("conversation", CONV_TRACE), ("toolagent", TOOL_TRACE)):
        raw_lines = (root / rel).read_bytes().splitlines()
        arrivals: dict[int, tuple[int, int]] = {}
        ticks_set: set[int] = set()
        seen_all: set[tuple[int, ...]] = set()
        seen_qual: set[tuple[int, ...]] = set()
        total_reqs = 0
        qual_reqs = 0
        reusable_all = 0
        reusable_qual = 0
        last_ms = None
        for idx, line in enumerate(raw_lines, 1):
            rec = json.loads(line)
            last_ms = rec["timestamp"]
            ticks_set.add(last_ms)
            total_reqs += 1
            inp, out = rec["input_length"], rec["output_length"]
            hashes = rec["hash_ids"]
            full_blocks = inp // BLOCK_TOKENS
            prefix: tuple[int, ...] = ()
            matched = 0
            for h in hashes[:full_blocks]:
                prefix = prefix + (h,)
                if prefix in seen_all:
                    matched += 1
                else:
                    break
            reusable_all += matched * BLOCK_TOKENS
            prefix = ()
            for h in hashes[:full_blocks]:
                prefix = prefix + (h,)
                seen_all.add(prefix)
            if inp > 0 and out > 0 and inp + out <= 8192:
                qual_reqs += 1
                arrivals[idx] = (last_ms, out)
                prefix = ()
                matched_q = 0
                for h in hashes[:full_blocks]:
                    prefix = prefix + (h,)
                    if prefix in seen_qual:
                        matched_q += 1
                    else:
                        break
                reusable_qual += matched_q * BLOCK_TOKENS
                prefix = ()
                for h in hashes[:full_blocks]:
                    prefix = prefix + (h,)
                    seen_qual.add(prefix)
        ticks_sorted = sorted(ticks_set)
        tick_gaps = [b - a for a, b in zip(ticks_sorted, ticks_sorted[1:])]
        require(
            last_ms == 3_536_999 and (len(ticks_sorted), min(tick_gaps), max(tick_gaps)) == (1180, 2997, 3003),
            f"{trace}: source tick grid disagrees with pinned registration",
        )
        arrivals_by_trace[trace] = arrivals
        qualification[trace] = {
            "total_requests": total_reqs,
            "qualified_requests": qual_reqs,
            "request_retention_pct": round(100.0 * qual_reqs / total_reqs, 2),
            "reusable_tokens_all": reusable_all,
            "reusable_tokens_qualified": reusable_qual,
            "reusable_retention_pct": round(100.0 * reusable_qual / reusable_all, 2),
        }
    return arrivals_by_trace, qualification


# ---------------------------------------------------------------------------
# Tab 1: Mooncake example pair, 768 MiB synthetic crossover, A100 sensitivity
# ---------------------------------------------------------------------------

def parse_mooncake_pair(root: Path) -> dict[str, object]:
    lines = (root / PAIR_EXAMPLE).read_text(encoding="utf-8").strip().splitlines()
    require(len(lines) == 2, "mooncake-pair.jsonl must contain exactly 2 records")
    p1, p2 = (json.loads(line) for line in lines)
    full1 = p1["input_length"] // BLOCK_TOKENS
    full2 = p2["input_length"] // BLOCK_TOKENS
    matched = 0
    for h1, h2 in zip(p1["hash_ids"][:full1], p2["hash_ids"][:full2]):
        if h1 == h2:
            matched += 1
        else:
            break
    reusable_tokens = matched * BLOCK_TOKENS
    local_tokens = p2["input_length"] - reusable_tokens
    require(reusable_tokens == 6144 and local_tokens == 328, "mooncake-pair prefix math mismatch")
    return {
        "prompt1": {
            "timestamp_ms": p1["timestamp"],
            "input_tokens": p1["input_length"],
            "output_tokens": p1["output_length"],
            "full_blocks": full1,
            "tail_tokens": p1["input_length"] - full1 * BLOCK_TOKENS,
            "hash_ids": p1["hash_ids"],
        },
        "prompt2": {
            "timestamp_ms": p2["timestamp"],
            "input_tokens": p2["input_length"],
            "output_tokens": p2["output_length"],
            "full_blocks": full2,
            "tail_tokens": local_tokens,
            "hash_ids": p2["hash_ids"],
        },
        "matched_blocks": matched,
        "reusable_tokens": reusable_tokens,
        "reusable_mib": (matched * BLOCK_BYTES) // MIB,
        "local_tokens": local_tokens,
    }


def compute_a100_sensitivity(root: Path, paper_cfg: dict[str, object]) -> dict[str, object]:
    protocol = paper_cfg["protocol"]
    chunk = int(protocol["prefill_chunk_tokens"])
    base_bw = int(protocol["link_bytes_per_second"])
    with (root / A100_PROFILE).open(newline="", encoding="utf-8") as f:
        grid = {
            (r["phase"], int(r["cached_bucket_tokens"]), int(r["new_tokens_per_request"])): int(r["predicted_ns"])
            for r in csv.DictReader(f)
            if r["batch_size"] == "1"
        }
    saved_ns = sum(grid["prefill", c, chunk] for c in range(0, 6144, chunk))
    backlog_ns = sum(grid["prefill", c, chunk] for c in range(0, 512, chunk)) + grid["decode", 512, 1]
    cells = []
    for c_scale in (0.5, 1.0, 2.0):
        for b_scale in (0.5, 1.0, 2.0):
            copy_idle_ns = (768 * MIB) * 1e9 / (b_scale * base_bw)
            copy_cont_ns = 2.0 * copy_idle_ns
            wait_ns = c_scale * backlog_ns
            recompute_ns = c_scale * saved_ns

            def pick(t_ns: float) -> str:
                return min(
                    (("wait", wait_ns), ("recompute", recompute_ns), ("transfer", t_ns)),
                    key=lambda x: x[1],
                )[0]

            cells.append(
                {
                    "compute_scale": c_scale,
                    "bandwidth_scale": b_scale,
                    "bandwidth_gib_s": round(b_scale * base_bw / GIB, 3),
                    "wait_ms": round(wait_ns / MS, 3),
                    "recompute_ms": round(recompute_ns / MS, 3),
                    "transfer_idle_ms": round(copy_idle_ns / MS, 3),
                    "transfer_contested_ms": round(copy_cont_ns / MS, 3),
                    "winner_idle": pick(copy_idle_ns),
                    "winner_contested": pick(copy_cont_ns),
                }
            )
    return {
        "prefix_mib": 768,
        "saved_chunks": 6144 // chunk,
        "base_saved_prefill_ms": round(saved_ns / MS, 3),
        "base_backlog_ms": round(backlog_ns / MS, 3),
        "base_link_gib_s": base_bw / GIB,
        "cells": cells,
    }


def parse_primary(
    paper_dir: Path,
    paper_cfg: dict[str, object],
    arrivals_by_trace: dict[str, dict[int, tuple[int, int]]],
) -> tuple[dict[str, object], dict[str, str]]:
    complete_marker = paper_dir / "COMPLETE"
    require(complete_marker.is_file(), f"{paper_dir}: missing COMPLETE marker")
    consumed_digests: dict[str, str] = {
        "paper/COMPLETE": sha256_file(complete_marker),
    }

    protocol = paper_cfg["protocol"]
    windows_ms = protocol["measurement_windows_ms"]
    warmup_ms = int(protocol["warmup_ms"])
    followup_ms = int(protocol["followup_ms"])
    warmup_ns = warmup_ms * MS
    ttft_ns = int(protocol["ttft_ms"]) * MS
    tpot_ns = int(protocol["tpot_ms"]) * MS
    loads = [float(x) for x in protocol["offered_load_multipliers"]]

    def read_csv_rows(rel_path: str) -> list[dict[str, str]]:
        path = paper_dir / rel_path
        require(path.is_file(), f"missing primary artifact: {rel_path}")
        raw_bytes = path.read_bytes()
        consumed_digests[f"paper/{rel_path}"] = sha256_bytes(raw_bytes)
        return list(csv.DictReader(io.StringIO(raw_bytes.decode("utf-8"))))

    def index_unique(rows: list[dict[str, str]], keys: tuple[str, ...], name: str) -> dict[tuple[str, ...], dict[str, str]]:
        idx: dict[tuple[str, ...], dict[str, str]] = {}
        for r in rows:
            k = tuple(r[c] for c in keys)
            require(k not in idx, f"{name}: duplicate row key {k}")
            idx[k] = r
        return idx

    # 1. Crossover synthetic grid reconciled against exact forced-action equations
    expected_bks = [int(x) for x in paper_cfg["crossover"]["backlog_ms"]]
    expected_bws = [int(x) for x in paper_cfg["crossover"]["bandwidth_mib_s"]]
    crossover_raw = read_csv_rows("crossover.csv")
    expected_cx_count = 2 * len(expected_bks) * len(expected_bws)
    require(
        len(crossover_raw) == expected_cx_count,
        f"crossover.csv: expected {expected_cx_count} rows, got {len(crossover_raw)}",
    )
    crossover_rows = []
    seen_cx: dict[tuple[bool, int, int], dict[str, object]] = {}
    for r in crossover_raw:
        comp_str = r["competing_copy"]
        require(comp_str in ("true", "false"), f"crossover.csv: invalid competing_copy {comp_str!r}")
        competing = comp_str == "true"
        bk = int(r["a_backlog_ms"])
        bw = int(r["bandwidth_mib_s"])
        key = (competing, bk, bw)
        require(key not in seen_cx, f"crossover.csv: duplicate cell {key}")
        w_ns, rec_ns, tr_ns = int(r["wait_ns"]), int(r["recompute_ns"]), int(r["transfer_ns"])
        exp_w_ns = (bk + 10) * MS
        exp_rec_ns = 100 * MS
        exp_tr_ns = ((768 * (2 if competing else 1) * 1_000_000_000 + bw - 1) // bw) + 10 * MS
        require(
            (w_ns, rec_ns, tr_ns) == (exp_w_ns, exp_rec_ns, exp_tr_ns),
            f"crossover.csv {key}: forced timings {(w_ns, rec_ns, tr_ns)} disagree with synthetic equations {(exp_w_ns, exp_rec_ns, exp_tr_ns)}",
        )
        # Exact tie detection directly on raw nanosecond integers (wait < recompute < transfer tie-break)
        min_ns = min(w_ns, rec_ns, tr_ns)
        tied = [name for name, val in (("wait", w_ns), ("recompute", rec_ns), ("transfer", tr_ns)) if val == min_ns]
        require(
            r["winner"] == tied[0],
            f"crossover.csv {key}: winner {r['winner']!r} disagrees with exact tie-break {tied[0]!r}",
        )
        row_obj: dict[str, object] = {
            "competing_copy": competing,
            "a_backlog_ms": bk,
            "bandwidth_mib_s": bw,
            "wait_ns": w_ns,
            "recompute_ns": rec_ns,
            "transfer_ns": tr_ns,
            "min_ns": min_ns,
            "wait_ms": w_ns / MS,
            "recompute_ms": rec_ns / MS,
            "transfer_ms": tr_ns / MS,
            "csv_winner": r["winner"],
            "tied_winners": tied,
            "is_tie": len(tied) > 1,
        }
        seen_cx[key] = row_obj
        crossover_rows.append(row_obj)

    expected_cx_keys = set(itertools.product((False, True), expected_bks, expected_bws))
    require(set(seen_cx) == expected_cx_keys, "crossover.csv: grid keys disagree with paper.toml axes")

    csv_winner_changes = 0
    outright_flips = 0
    outright_to_wait = 0
    outright_to_recompute = 0
    into_exact_ties = 0
    into_tie_wt = 0
    into_tie_wr = 0
    tie_resolved_same_csv = 0
    for bk in expected_bks:
        for bw in expected_bws:
            idle = seen_cx[(False, bk, bw)]
            cont = seen_cx[(True, bk, bw)]
            if idle["csv_winner"] != cont["csv_winner"]:
                csv_winner_changes += 1
                if not idle["is_tie"] and not cont["is_tie"]:
                    outright_flips += 1
                    if cont["csv_winner"] == "wait":
                        outright_to_wait += 1
                    elif cont["csv_winner"] == "recompute":
                        outright_to_recompute += 1
                    transition = "outright_flip"
                elif not idle["is_tie"] and cont["is_tie"]:
                    into_exact_ties += 1
                    tied_set = tuple(cont["tied_winners"])
                    if tied_set == ("wait", "transfer"):
                        into_tie_wt += 1
                    elif tied_set == ("wait", "recompute"):
                        into_tie_wr += 1
                    transition = "into_tie"
                else:
                    transition = "other_change"
            elif idle["tied_winners"] != cont["tied_winners"]:
                tie_resolved_same_csv += 1
                transition = "tie_resolved_same_csv"
            else:
                transition = "unchanged"
            idle["transition"] = transition
            cont["transition"] = transition

    require(
        outright_flips + into_exact_ties == csv_winner_changes
        and outright_to_wait + outright_to_recompute == outright_flips
        and into_tie_wt + into_tie_wr == into_exact_ties,
        f"crossover.csv: unexpected transition breakdown ({outright_flips} [{outright_to_wait}W/{outright_to_recompute}R] + {into_exact_ties} [{into_tie_wt}WT/{into_tie_wr}WR] != {csv_winner_changes})",
    )
    crossover_summary = {
        "grid_points": len(expected_bks) * len(expected_bws),
        "total_rows": len(crossover_rows),
        "tie_rows": sum(1 for row in crossover_rows if row["is_tie"]),
        "csv_winner_changes": csv_winner_changes,
        "outright_flips": outright_flips,
        "outright_to_wait": outright_to_wait,
        "outright_to_recompute": outright_to_recompute,
        "into_exact_ties": into_exact_ties,
        "into_tie_wt": into_tie_wt,
        "into_tie_wr": into_tie_wr,
        "tie_resolved_same_csv": tie_resolved_same_csv,
    }

    # 2. Full reconciliation of windows.csv, deltas.csv, and pooled.csv against all 96 ledgers + Mooncake sources
    def validate_primary_ledger_rows(
        rows: list[dict[str, str]],
        source_arrivals: dict[int, tuple[int, int]],
        ledger_rel: str,
    ) -> None:
        for r in rows:
            req_id = int(r["request_id"])
            require(req_id in source_arrivals, f"{ledger_rel}: unknown source request_id {req_id}")
            _, source_output_length = source_arrivals[req_id]
            status = r["status"]
            worker = r["worker"]
            action = r["action"]
            emitted = int(r["emitted_tokens"])
            arr_ns = int(r["arrival_ns"])
            require(
                status in ("completed", "rejected", "decode_capacity_failure"),
                f"{ledger_rel} req {req_id}: invalid status {status!r}",
            )
            require(
                r["contested_opportunity"] in ("true", "false"),
                f"{ledger_rel} req {req_id}: invalid contested_opportunity {r['contested_opportunity']!r}",
            )
            if status == "rejected":
                require(
                    worker == "" and action == "" and emitted == 0,
                    f"{ledger_rel} req {req_id}: rejected row must have empty worker/action and 0 emitted tokens",
                )
            else:
                require(
                    worker in ("A", "B") and action in ("wait", "recompute", "transfer"),
                    f"{ledger_rel} req {req_id}: invalid worker/action ({worker!r}, {action!r}) for status {status!r}",
                )
            require(
                0 <= emitted <= source_output_length,
                f"{ledger_rel} req {req_id}: emitted_tokens {emitted} outside [0, {source_output_length}]",
            )
            require(
                (status == "completed") == (emitted == source_output_length),
                f"{ledger_rel} req {req_id}: status {status!r} disagrees with emitted_tokens {emitted} vs source output_length {source_output_length}",
            )
            if emitted == 0:
                require(
                    r["first_token_ns"] == "" and r["last_token_ns"] == "",
                    f"{ledger_rel} req {req_id}: zero emitted tokens with non-empty token timestamps",
                )
            else:
                require(
                    r["first_token_ns"] != "" and r["last_token_ns"] != "",
                    f"{ledger_rel} req {req_id}: missing token timestamps for emitted_tokens={emitted}",
                )
                first_ns = int(r["first_token_ns"])
                last_ns = int(r["last_token_ns"])
                require(
                    arr_ns < first_ns <= last_ns and (emitted == 1) == (first_ns == last_ns),
                    f"{ledger_rel} req {req_id}: invalid token timestamps ({arr_ns}, {first_ns}, {last_ns}) for emitted_tokens={emitted}",
                )

    def is_on_time(row: dict[str, str]) -> bool:
        if row["status"] != "completed":
            return False
        first = int(row["first_token_ns"])
        arr = int(row["arrival_ns"])
        last = int(row["last_token_ns"])
        emitted = int(row["emitted_tokens"])
        return first - arr <= ttft_ns and last - first <= (emitted - 1) * tpot_ns

    windows_raw = read_csv_rows("windows.csv")
    deltas_raw = read_csv_rows("deltas.csv")
    pooled_raw = read_csv_rows("pooled.csv")
    require(len(windows_raw) == 96, f"windows.csv: expected 96 rows, got {len(windows_raw)}")
    require(len(deltas_raw) == 24, f"deltas.csv: expected 24 rows, got {len(deltas_raw)}")
    require(len(pooled_raw) == 32, f"pooled.csv: expected 32 rows, got {len(pooled_raw)}")

    windows_idx = index_unique(windows_raw, ("trace", "load", "window_start_ms", "policy"), "windows.csv")
    deltas_idx = index_unique(deltas_raw, ("trace", "load", "window_start_ms"), "deltas.csv")
    pooled_idx = index_unique(pooled_raw, ("trace", "load", "policy"), "pooled.csv")

    tol = 1e-12
    reconciled_ledgers: dict[tuple[str, str, int, str], list[dict[str, str]]] = {}
    for trace in TRACES:
        source_arrivals = arrivals_by_trace[trace]
        for load in loads:
            load_key = f"{load:g}"
            total_ns = 0
            total_n = 0
            successes = [0] * len(PRIMARY_POLICIES)
            for start, end in windows_ms:
                origin = start - warmup_ms
                ns = lambda ms, o=origin, ld=load: round((ms - o) * 1_000_000 / ld)
                expected_arrivals = [
                    (req_id, ns(ts_ms))
                    for req_id, (ts_ms, _out) in source_arrivals.items()
                    if origin <= ts_ms < end + followup_ms
                ]
                start_ns = ns(start)
                end_ns = ns(end)
                duration = end_ns - start_ns
                rates: list[float] = []
                run_bytes_by_policy: dict[str, int] = {}
                nominal_contested = 0
                window_n = 0
                for p_idx, policy in enumerate(PRIMARY_POLICIES):
                    ledger_rel = f"{trace}-{load_key}-{start}-{policy}.csv"
                    rows = read_csv_rows(ledger_rel)
                    reconciled_ledgers[(trace, load_key, start, policy)] = rows
                    actual_arrivals = [(int(r["request_id"]), int(r["arrival_ns"])) for r in rows]
                    require(
                        actual_arrivals == expected_arrivals,
                        f"{ledger_rel}: ledger request IDs or arrival ticks disagree with pinned source trace",
                    )
                    validate_primary_ledger_rows(rows, source_arrivals, ledger_rel)
                    cohort = [r for r in rows if start_ns <= int(r["arrival_ns"]) < end_ns]
                    n = len(cohort)
                    require(n > 0, f"{ledger_rel}: empty measurement cohort")
                    if p_idx == 0:
                        window_n = n
                    else:
                        require(n == window_n, f"{ledger_rel}: cohort size mismatch across policies")
                    good = sum(is_on_time(r) for r in cohort)
                    contested = sum(r["contested_opportunity"] == "true" for r in cohort)
                    incomplete = sum(r["status"] != "completed" for r in cohort)
                    ttft_misses = sum(
                        (not r["first_token_ns"]) or (int(r["first_token_ns"]) - int(r["arrival_ns"]) > ttft_ns)
                        for r in cohort
                    )
                    tpot_misses = sum(
                        int(r["emitted_tokens"]) >= 2
                        and (int(r["last_token_ns"]) - int(r["first_token_ns"]) > (int(r["emitted_tokens"]) - 1) * tpot_ns)
                        for r in cohort
                    )
                    act_counts = {
                        a: sum((r["action"] or "none") == a for r in cohort)
                        for a in ("wait", "recompute", "transfer", "none")
                    }
                    require(sum(act_counts.values()) == n, f"{ledger_rel}: action counts do not sum to offered")
                    cohort_ttfts = sorted(
                        int(r["first_token_ns"]) - int(r["arrival_ns"])
                        for r in cohort
                        if r["first_token_ns"]
                    )
                    exp_p95 = str(cohort_ttfts[(95 * len(cohort_ttfts) + 99) // 100 - 1]) if cohort_ttfts else ""
                    rate = good * 1e9 / duration
                    frac = good / n

                    w_key = (trace, load_key, str(start), policy)
                    require(w_key in windows_idx, f"windows.csv: missing row {w_key}")
                    s = windows_idx.pop(w_key)
                    expected_ints = {
                        "start_ns": start_ns,
                        "end_ns": end_ns,
                        "offered": n,
                        "on_time": good,
                        "contested": contested,
                        "incomplete": incomplete,
                        "ttft_misses": ttft_misses,
                        "tpot_misses": tpot_misses,
                        **act_counts,
                    }
                    for col, exp_val in expected_ints.items():
                        got_val = int(s[col])
                        require(
                            got_val == exp_val,
                            f"windows.csv {w_key} {col}: got {got_val}, expected {exp_val} from ledger",
                        )
                    require(
                        s["p95_ttft_ns"] == exp_p95,
                        f"windows.csv {w_key} p95_ttft_ns: got {s['p95_ttft_ns']!r}, expected {exp_p95!r} from ledger",
                    )
                    run_bytes = int(s["run_bytes"])
                    has_transfer = any(r["action"] == "transfer" for r in rows)
                    require(
                        run_bytes >= 0
                        and run_bytes % BLOCK_BYTES == 0
                        and (policy not in ("shortest", "local") or run_bytes == 0)
                        and (has_transfer == (run_bytes > 0)),
                        f"windows.csv {w_key}: invalid run_bytes {run_bytes} (has_transfer={has_transfer})",
                    )
                    run_bytes_by_policy[policy] = run_bytes
                    require(
                        math.isclose(float(s["goodput_per_s"]), rate, rel_tol=tol, abs_tol=tol),
                        f"windows.csv {w_key} goodput_per_s: got {s['goodput_per_s']}, expected {rate}",
                    )
                    require(
                        math.isclose(float(s["on_time_fraction"]), frac, rel_tol=tol, abs_tol=tol),
                        f"windows.csv {w_key} on_time_fraction: got {s['on_time_fraction']}, expected {frac}",
                    )
                    if policy == "nominal":
                        nominal_contested = contested
                    rates.append(rate)
                    successes[p_idx] += good

                if reconciled_ledgers[(trace, load_key, start, "nominal")] == reconciled_ledgers[(trace, load_key, start, "aware")]:
                    require(
                        run_bytes_by_policy["nominal"] == run_bytes_by_policy["aware"],
                        f"windows.csv {(trace, load_key, start)}: nominal run_bytes {run_bytes_by_policy['nominal']} "
                        f"disagrees with identical-ledger aware run_bytes {run_bytes_by_policy['aware']}",
                    )

                d_key = (trace, load_key, str(start))
                require(d_key in deltas_idx, f"deltas.csv: missing row {d_key}")
                d = deltas_idx.pop(d_key)
                require(
                    int(d["offered"]) == window_n and int(d["nominal_contested"]) == nominal_contested,
                    f"deltas.csv {d_key}: offered or nominal_contested disagrees with ledgers",
                )
                require(
                    math.isclose(float(d["nominal_contested_fraction"]), nominal_contested / window_n, rel_tol=tol, abs_tol=tol),
                    f"deltas.csv {d_key}: nominal_contested_fraction disagrees with ledgers",
                )
                exp_aw_nom = rates[3] - rates[2]
                exp_nom_loc = rates[2] - rates[1]
                require(
                    math.isclose(float(d["aware_minus_nominal_per_s"]), exp_aw_nom, rel_tol=tol, abs_tol=tol),
                    f"deltas.csv {d_key}: aware_minus_nominal_per_s disagrees with ledgers",
                )
                require(
                    math.isclose(float(d["nominal_minus_local_per_s"]), exp_nom_loc, rel_tol=tol, abs_tol=tol),
                    f"deltas.csv {d_key}: nominal_minus_local_per_s disagrees with ledgers",
                )
                require(
                    float(d["aware_minus_nominal_per_s"]) == 0.0,
                    f"deltas.csv {d_key}: expected zero aware-nominal delta, got {d['aware_minus_nominal_per_s']}",
                )
                total_ns += duration
                total_n += window_n

            for policy, good in zip(PRIMARY_POLICIES, successes, strict=True):
                p_key = (trace, load_key, policy)
                require(p_key in pooled_idx, f"pooled.csv: missing row {p_key}")
                point = pooled_idx.pop(p_key)
                exp_off_rps = total_n * 1e9 / total_ns
                exp_good_rps = good * 1e9 / total_ns
                require(
                    math.isclose(float(point["offered_per_s"]), exp_off_rps, rel_tol=tol, abs_tol=tol),
                    f"pooled.csv {p_key} offered_per_s: got {point['offered_per_s']}, expected {exp_off_rps}",
                )
                require(
                    math.isclose(float(point["goodput_per_s"]), exp_good_rps, rel_tol=tol, abs_tol=tol),
                    f"pooled.csv {p_key} goodput_per_s: got {point['goodput_per_s']}, expected {exp_good_rps}",
                )

    require(not windows_idx and not deltas_idx and not pooled_idx, "unconsumed rows in windows/deltas/pooled CSVs")

    pooled = [
        {
            "trace": r["trace"],
            "load": float(r["load"]),
            "policy": r["policy"],
            "offered_per_s": float(r["offered_per_s"]),
            "goodput_per_s": float(r["goodput_per_s"]),
        }
        for r in pooled_raw
    ]

    deltas = [
        {
            "trace": r["trace"],
            "load": float(r["load"]),
            "window_start_ms": int(r["window_start_ms"]),
            "aware_minus_nominal_per_s": float(r["aware_minus_nominal_per_s"]),
            "nominal_minus_local_per_s": float(r["nominal_minus_local_per_s"]),
            "nominal_contested": int(r["nominal_contested"]),
            "offered": int(r["offered"]),
        }
        for r in deltas_raw
    ]

    # 3. 1x Boundary controls verified directly from all 36 control ledgers + 6 reference ledgers
    controls = {}
    for trace in TRACES:
        trace_controls = []
        for control, label in (
            ("reference", "Matched primary run"),
            ("unique", "Request-unique prefix"),
            ("ample", "16x bandwidth (200 GiB/s)"),
            ("delayed", "100 ms old reports"),
        ):
            totals = [0, 0]
            offered_total = 0
            seconds = 0.0
            for start, end in windows_ms:
                ref_rows = reconciled_ledgers[(trace, "1", start, "nominal")]
                paired = []
                for idx, pol in enumerate(("nominal", "aware")):
                    if control == "reference":
                        run_rows = reconciled_ledgers[(trace, "1", start, pol)]
                    else:
                        ctrl_rel = f"controls/{trace}-1-{start}-{control}-{pol}.csv"
                        run_rows = read_csv_rows(ctrl_rel)
                        validate_primary_ledger_rows(run_rows, arrivals_by_trace[trace], ctrl_rel)
                    require(
                        [(x["request_id"], x["arrival_ns"]) for x in run_rows]
                        == [(x["request_id"], x["arrival_ns"]) for x in ref_rows],
                        f"control arrival mismatch: {trace} {control} {start} {pol}",
                    )
                    paired.append(run_rows)
                    in_win = [
                        x
                        for x in run_rows
                        if warmup_ns <= int(x["arrival_ns"]) < warmup_ns + (end - start) * MS
                    ]
                    if idx == 0:
                        offered_total += len(in_win)
                    totals[idx] += sum(is_on_time(x) for x in in_win)
                require(paired[0] == paired[1], f"{trace} {control} {start}: nominal and aware ledgers diverged")
                if control == "unique":
                    require(all(x["action"] != "transfer" for x in paired[0]), f"{trace} unique: unexpected transfer")
                seconds += (end - start) / 1000.0
            trace_controls.append(
                {
                    "control": control,
                    "label": label,
                    "offered": offered_total,
                    "seconds": seconds,
                    "on_time_nominal": totals[0],
                    "on_time_aware": totals[1],
                    "goodput_rps": round(totals[0] / seconds, 4),
                }
            )
        controls[trace] = trace_controls

    # Contested opportunity counts by trace and load from reconciled windows.csv (nominal)
    contested_summary = {}
    for trace in TRACES:
        by_load = []
        for load in (0.5, 1.0, 2.0, 4.0):
            rows_w = [
                r for r in windows_raw
                if r["trace"] == trace and float(r["load"]) == load and r["policy"] == "nominal"
            ]
            by_load.append(
                {
                    "load": load,
                    "offered": sum(int(r["offered"]) for r in rows_w),
                    "contested": sum(int(r["contested"]) for r in rows_w),
                    "on_time": sum(int(r["on_time"]) for r in rows_w),
                }
            )
        contested_summary[trace] = by_load

    return (
        {
            "crossover": {
                "backlogs_ms": expected_bks,
                "bandwidths_mib_s": expected_bws,
                "summary": crossover_summary,
                "rows": crossover_rows,
            },
            "pooled": pooled,
            "deltas": deltas,
            "controls": controls,
            "contested_by_load": contested_summary,
        },
        consumed_digests,
    )


# ---------------------------------------------------------------------------
# Held-out replication & Continuous 2x2x2 trace matrix
# ---------------------------------------------------------------------------

def normalize_ledger(run: dict[str, object], expected: dict[int, tuple[int, int]], origin_ms: int) -> dict[int, dict[str, object]]:
    ledger = run["ledger"]
    require([i for i, _ in ledger] == list(expected), "missing, extra or reordered ledger IDs")
    rows: dict[int, dict[str, object]] = {}
    offset = origin_ms * MS
    for i, row in ledger:
        tick_ms, output = expected[i]
        tick = row["arrival_ns"] + offset
        require(tick == tick_ms * MS, f"request {i}: wrong arrival tick")
        first = row["first_ns"] + offset if row["first_ns"] is not None else None
        last = row["last_ns"] + offset if row["last_ns"] is not None else None
        n, status, placement = row["emitted"], row["status"], row["placement"]
        require(
            status in ("completed", "rejected", "decode_capacity_failure")
            and (placement is None) == (status == "rejected")
            and 0 <= n <= output
            and (status == "completed") == (n == output)
            and (status != "rejected" or n == 0),
            f"request {i}: invalid completion accounting",
        )
        require(
            (first is None and last is None)
            if n == 0
            else (first is not None and last is not None and tick < first <= last and (n == 1) == (first == last)),
            f"request {i}: invalid token ticks",
        )
        ttft = first - tick if n else None
        miss_ttft = ttft is None or ttft > TTFT_TARGET_NS
        miss_tpot = n >= 2 and (last - first) > TPOT_TARGET_NS * (n - 1)
        rows[i] = dict(
            row,
            arrival_ns=tick,
            first_ns=first,
            last_ns=last,
            ttft=ttft,
            tpot=(last - first) / (n - 1) if n >= 2 else None,
            miss_ttft=miss_ttft,
            miss_tpot=miss_tpot,
            on_time=(status == "completed" and not (miss_ttft or miss_tpot)),
        )
    return rows


def parse_replication(raw_text: str, arrivals_by_trace: dict[str, dict[int, tuple[int, int]]]) -> dict[str, object]:
    raw = json.loads(raw_text)
    require(raw["registration_sha256"] == PINNED_SHA256[FOLLOWUP_CONFIG], "replication: registration mismatch")
    require((raw["ttft_target_ns"], raw["tpot_target_ns"]) == (TTFT_TARGET_NS, TPOT_TARGET_NS), "replication: wrong targets")
    require(
        [(b["reset_ms"], *b["measure_ms"], b["feed_end_ms"]) for b in raw["blocks"]] == REPLICATION_BLOCKS,
        "replication: wrong block bounds",
    )
    require([t["trace"] for t in raw["traces"]] == list(TRACES), "replication: trace order mismatch")

    pooled_rows = []
    block_rows = []
    history_rows = []

    for trace_run in raw["traces"]:
        trace = trace_run["trace"]
        arrivals = arrivals_by_trace[trace]
        cohorts = [[i for i, (t_ms, _) in arrivals.items() if a <= t_ms < b] for _, a, b, _ in REPLICATION_BLOCKS]
        all_measured = [i for ids in cohorts for i in ids]
        reset_runs = trace_run["reset"]
        require(len(reset_runs) == len(REPLICATION_BLOCKS), f"{trace}: expected 26 reset blocks")

        reset_good_by_block: list[set[int]] = []
        for protocol in ("reset", "continuous"):
            nom_table: dict[int, dict[str, object]] = {}
            awa_table: dict[int, dict[str, object]] = {}
            opp_table: dict[int, dict[str, object]] = {}

            if protocol == "continuous":
                pair = trace_run["continuous"]
                require(pair["origin_ms"] == 0, "continuous origin_ms must be 0")
                nom_table = normalize_ledger(pair["nominal"], arrivals, 0)
                awa_table = normalize_ledger(pair["aware"], arrivals, 0)
                opp_table = dict(pair["opportunities"])
                require(list(opp_table) == list(arrivals), "continuous opportunities order mismatch")
                require(pair["first_difference_source_ns_and_id"] is None, "unexpected continuous placement diff")

            for blk_idx, ((start, a, b, end), ids) in enumerate(zip(REPLICATION_BLOCKS, cohorts, strict=True), 1):
                if protocol == "reset":
                    feed = {i: v for i, v in arrivals.items() if start <= v[0] < end}
                    pair = reset_runs[blk_idx - 1]
                    require(pair["origin_ms"] == start, f"{trace} reset {blk_idx}: wrong origin_ms")
                    nom_part = normalize_ledger(pair["nominal"], feed, start)
                    awa_part = normalize_ledger(pair["aware"], feed, start)
                    opp_part = dict(pair["opportunities"])
                    require(list(opp_part) == list(feed), f"{trace} reset {blk_idx}: opp order mismatch")
                    require(pair["first_difference_source_ns_and_id"] is None, f"{trace} reset {blk_idx}: unexpected diff")
                    nom_table.update(nom_part)
                    awa_table.update(awa_part)
                    opp_table.update(opp_part)

                sec = (b - a) / 1000.0
                good_n = {i for i in ids if nom_table[i]["on_time"]}
                good_a = {i for i in ids if awa_table[i]["on_time"]}
                gained = len(good_a - good_n)
                lost = len(good_n - good_a)
                block_rows.append(
                    {
                        "trace": trace,
                        "protocol": protocol,
                        "block": blk_idx,
                        "start_ms": a,
                        "end_ms": b,
                        "offered": len(ids),
                        "nominal_on_time": len(good_n),
                        "aware_on_time": len(good_a),
                        "gained": gained,
                        "lost": lost,
                        "delta_goodput_rps": (gained - lost) / sec,
                    }
                )
                if protocol == "reset":
                    reset_good_by_block.append(good_n)

            # Pooled stats over 26 blocks (1,560 s)
            total_sec = sum((b - a) / 1000.0 for _, a, b, _ in REPLICATION_BLOCKS)
            good_n_all = {i for i in all_measured if nom_table[i]["on_time"]}
            good_a_all = {i for i in all_measured if awa_table[i]["on_time"]}
            offered_all = len(all_measured)
            remote_plan = 0
            contested = 0
            exposed = 0
            flip = 0
            cal_errors = []
            without_token = 0
            for i in all_measured:
                o = opp_table[i]
                sel = [o["nominal"]["worker"], o["nominal"]["action"]] if o["nominal"] else None
                shd = [o["aware"]["worker"], o["aware"]["action"]] if o["aware"] else None
                is_flip = sel != shd
                require(
                    is_flip <= o["exposed"] <= o["contested"] <= o["remote_plan"]
                    and o["contested"] == nom_table[i]["contested"]
                    and sel == nom_table[i]["placement"],
                    f"replication {trace} {protocol} req {i}: invalid funnel flags",
                )
                remote_plan += int(o["remote_plan"])
                contested += int(o["contested"])
                exposed += int(o["exposed"])
                flip += int(is_flip)
                actual_ttft = nom_table[i]["ttft"]
                if actual_ttft is None:
                    without_token += 1
                else:
                    cal_errors.append(o["nominal"]["predicted_ttft_ns"] - actual_ttft)

            pooled_rows.append(
                {
                    "trace": trace,
                    "protocol": protocol,
                    "blocks": len(REPLICATION_BLOCKS),
                    "measure_seconds": total_sec,
                    "offered": offered_all,
                    "nominal_on_time": len(good_n_all),
                    "aware_on_time": len(good_a_all),
                    "nominal_goodput_rps": round(len(good_n_all) / total_sec, 4),
                    "aware_goodput_rps": round(len(good_a_all) / total_sec, 4),
                    "gained": len(good_a_all - good_n_all),
                    "lost": len(good_n_all - good_a_all),
                    "funnel": {
                        "offered": offered_all,
                        "remote_plan": remote_plan,
                        "remote_plan_pct": round(100.0 * remote_plan / offered_all, 2),
                        "contested": contested,
                        "contested_pct": round(100.0 * contested / offered_all, 2),
                        "exposed": exposed,
                        "flip": flip,
                    },
                    "calibration": {
                        "with_first_token": len(cal_errors),
                        "without_first_token": without_token,
                        "median_signed_error_ms": round(statistics.median(cal_errors) / MS, 1),
                        "overpredicted": sum(e > 0 for e in cal_errors),
                        "overpredicted_pct": round(100.0 * sum(e > 0 for e in cal_errors) / len(cal_errors), 2),
                    },
                }
            )
            if protocol == "continuous":
                reset_all = set().union(*reset_good_by_block)
                h_gain = len(good_n_all - reset_all)
                h_loss = len(reset_all - good_n_all)
                history_rows.append(
                    {
                        "trace": trace,
                        "continuous_minus_reset_gained": h_gain,
                        "continuous_minus_reset_lost": h_loss,
                        "net": h_gain - h_loss,
                        "delta_goodput_rps": round((h_gain - h_loss) / total_sec, 4),
                        "incomplete_continuous": sum(nom_table[i]["status"] != "completed" for i in all_measured),
                        "without_token_continuous": without_token,
                    }
                )

    return {"pooled": pooled_rows, "blocks": block_rows, "history": history_rows}


def parse_trace_matrix(raw_text: str, arrivals_by_trace: dict[str, dict[int, tuple[int, int]]]) -> dict[str, object]:
    raw = json.loads(raw_text)
    require(raw["registration_sha256"] == PINNED_SHA256[FOLLOWUP_CONFIG], "trace-matrix: registration mismatch")
    require(
        (raw["ttft_target_ns"], raw["tpot_target_ns"]) == (TTFT_TARGET_NS, TPOT_TARGET_NS)
        and (raw["bytes_per_block"], raw["projected_phase_cap"]) == (BLOCK_BYTES, PHASE_CAP),
        "trace-matrix: wrong targets, block bytes, or phase cap",
    )
    require(
        [(b["reset_ms"], *b["measure_ms"], b["feed_end_ms"]) for b in raw["blocks"]] == REPLICATION_BLOCKS,
        "trace-matrix: wrong block bounds",
    )
    keys = [(r["trace"], tuple(r["policy"][f] for f in MATRIX_FACTORS)) for r in raw["runs"]]
    require(keys == list(itertools.product(TRACES, MATRIX_POLICIES)), "trace-matrix: missing/reordered runs")
    runs_map = dict(zip(keys, raw["runs"], strict=True))

    intervals = [(a, b) for _, a, b, _ in REPLICATION_BLOCKS]
    total_sec = sum((b - a) / 1000.0 for a, b in intervals)

    pooled_cells = []
    pooled_pairs = []
    primary_contrast_blocks = []
    calibration_rows = []

    for trace in TRACES:
        arrivals = arrivals_by_trace[trace]
        cohorts = [[i for i, (t_ms, _) in arrivals.items() if a <= t_ms < b] for a, b in intervals]
        all_ids = [i for ids in cohorts for i in ids]
        ledgers: dict[tuple[str, str, str], dict[int, dict[str, object]]] = {}
        cohort_bytes: dict[tuple[str, str, str], list[int]] = {}
        whole_bytes: dict[tuple[str, str, str], int] = {}
        ref_cal: dict[int, dict[str, object] | None] = {}

        for pol in MATRIX_POLICIES:
            run = runs_map[trace, pol]
            rows = normalize_ledger(run, arrivals, 0)
            decisions = run["decisions"]
            require([i for i, _ in decisions] == list(rows), f"{trace} {pol}: decisions order mismatch")
            for i, d in decisions:
                r = rows[i]
                cuts = d["feasible_remote_cuts"]
                r["eligible"] = any(len(c) >= 2 for c in cuts)
                r["interior"] = False
                placement = r["placement"]
                if placement and placement[1]["kind"] == "transfer":
                    worker, action = placement
                    k = action["prefix_blocks"]
                    remote = cuts[("A", "B").index(worker)]
                    require(k in remote, f"{trace} {pol} req {i}: invalid cut")
                    r["interior"] = k < remote[-1]
                    require(not r["interior"] or pol[0] == "budgeted", f"{trace} {pol} req {i}: longest chose interior")
                r["fallback"] = bool(d["fell_back_to_serial"])
            receipts = run["receipt_ns"]
            require(
                receipts == sorted(receipts)
                and run["delivered_bytes"] == len(receipts) * BLOCK_BYTES
                == sum(d["selected_new_bytes"] for _, d in decisions),
                f"{trace} {pol}: receipt bytes mismatch",
            )
            whole_bytes[pol] = len(receipts) * BLOCK_BYTES
            cohort_bytes[pol] = [
                (bisect_left(receipts, b * MS) - bisect_left(receipts, a * MS)) * BLOCK_BYTES
                for a, b in intervals
            ]
            ledgers[pol] = rows
            if pol == MATRIX_REFERENCE:
                ref_cal = dict(run["calibration"])

        # Pooled cells (8 per trace)
        cell_map: dict[tuple[str, str, str], dict[str, object]] = {}
        for pol in MATRIX_POLICIES:
            m_rows = [ledgers[pol][i] for i in all_ids]
            on_time = sum(r["on_time"] for r in m_rows)
            c_bytes = sum(cohort_bytes[pol])
            cell = {
                "trace": trace,
                "menu": pol[0],
                "compute": pol[1],
                "link": pol[2],
                "offered": len(all_ids),
                "measure_seconds": total_sec,
                "on_time": on_time,
                "goodput_rps": round(on_time / total_sec, 5),
                "rejected": sum(r["status"] == "rejected" for r in m_rows),
                "decode_capacity_failures": sum(r["status"] == "decode_capacity_failure" for r in m_rows),
                "without_first_token": sum(r["ttft"] is None for r in m_rows),
                "eligible": sum(r["eligible"] for r in m_rows),
                "interior": sum(r["interior"] for r in m_rows),
                "fallback_measured": sum(r["fallback"] for r in m_rows),
                "fallback_whole": sum(r["fallback"] for r in ledgers[pol].values()),
                "cohort_receipt_gib": round(c_bytes / GIB, 3),
                "whole_receipt_gib": round(whole_bytes[pol] / GIB, 3),
                "cohort_receipt_bytes": c_bytes,
            }
            cell_map[pol] = cell
            pooled_cells.append(cell)

        # 12 single-factor paired contrasts (holding other 2 factors fixed)
        for varying_idx in range(3):
            fixed_indices = tuple(i for i in range(3) if i != varying_idx)
            for fixed_vals in itertools.product(*(MATRIX_LEVELS[i] for i in fixed_indices)):
                terms = [p for p in MATRIX_POLICIES if tuple(p[i] for i in fixed_indices) == fixed_vals]
                before_p, after_p = terms[0], terms[1]
                b_rows = [ledgers[before_p][i] for i in all_ids]
                a_rows = [ledgers[after_p][i] for i in all_ids]
                gained = sum(y["on_time"] and not x["on_time"] for x, y in zip(b_rows, a_rows, strict=True))
                lost = sum(x["on_time"] and not y["on_time"] for x, y in zip(b_rows, a_rows, strict=True))
                net = gained - lost
                ttft_diffs = [
                    y["ttft"] - x["ttft"]
                    for x, y in zip(b_rows, a_rows, strict=True)
                    if x["ttft"] is not None and y["ttft"] is not None
                ]
                tpot_diffs = [
                    y["tpot"] - x["tpot"]
                    for x, y in zip(b_rows, a_rows, strict=True)
                    if x["tpot"] is not None and y["tpot"] is not None
                ]
                byte_delta = cell_map[after_p]["cohort_receipt_bytes"] - cell_map[before_p]["cohort_receipt_bytes"]
                pooled_pairs.append(
                    {
                        "trace": trace,
                        "factor": MATRIX_FACTORS[varying_idx],
                        "held_fixed": " / ".join(fixed_vals),
                        "gained": gained,
                        "lost": lost,
                        "net_on_time": net,
                        "delta_goodput_rps": round(net / total_sec, 6),
                        "reaches_useful_gain": (net / total_sec) >= USEFUL_GAIN_RPS,
                        "delta_receipt_gib": round(byte_delta / GIB, 3),
                        "paired_median_ttft_delta_ms": round(statistics.median(ttft_diffs) / MS, 2) if ttft_diffs else None,
                        "paired_median_tpot_delta_ms": round(statistics.median(tpot_diffs) / MS, 2) if tpot_diffs else None,
                        "is_primary": (MATRIX_FACTORS[varying_idx] == "menu" and fixed_vals == ("scheduler-aware", "aware")),
                    }
                )

        # Per-block deltas for registered primary contrast (budgeted - longest at scheduler-aware/aware)
        p_lo = ("longest", "scheduler-aware", "aware")
        p_hi = ("budgeted", "scheduler-aware", "aware")
        for blk_idx, (ids, (a, b)) in enumerate(zip(cohorts, intervals, strict=True), 1):
            sec = (b - a) / 1000.0
            gained = sum(ledgers[p_hi][i]["on_time"] and not ledgers[p_lo][i]["on_time"] for i in ids)
            lost = sum(ledgers[p_lo][i]["on_time"] and not ledgers[p_hi][i]["on_time"] for i in ids)
            primary_contrast_blocks.append(
                {
                    "trace": trace,
                    "block": blk_idx,
                    "gained": gained,
                    "lost": lost,
                    "delta_goodput_rps": round((gained - lost) / sec, 6),
                }
            )

        # Same-action reference calibration (serial vs scheduler-aware)
        ser_errs = []
        sch_errs = []
        missing = 0
        for i in all_ids:
            actual = ledgers[MATRIX_REFERENCE][i]["ttft"]
            s = ref_cal[i]
            if actual is None:
                missing += 1
                continue
            require(s is not None, f"{trace}: token without calibration row at {i}")
            ser_errs.append(s["serial_predicted_ttft_ns"] - actual)
            sch_errs.append(s["scheduler_predicted_ttft_ns"] - actual)
        for model_name, errs in (("serial", ser_errs), ("scheduler", sch_errs)):
            abs_p = percentiles_ms([abs(e) for e in errs])
            calibration_rows.append(
                {
                    "trace": trace,
                    "model": model_name,
                    "with_first_token": len(errs),
                    "without_first_token": missing,
                    "median_signed_error_ms": round(statistics.median(errs) / MS, 1),
                    "median_abs_error_ms": round(abs_p["median_ms"], 1),
                    "p95_abs_error_ms": round(abs_p["p95_ms"], 1),
                }
            )

    return {
        "pooled_cells": pooled_cells,
        "pooled_pairs": pooled_pairs,
        "primary_contrast_blocks": primary_contrast_blocks,
        "calibration": calibration_rows,
    }


# ---------------------------------------------------------------------------
# Placement regret (6 registered reset cases)
# ---------------------------------------------------------------------------

def parse_placement_regret(
    raw_text: str,
    arrivals_by_trace: dict[str, dict[int, tuple[int, int]]] | None = None,
) -> list[dict[str, object]]:
    raw = json.loads(raw_text)
    require(raw["schema"] == "kv-crossover/placement-regret-v1", "placement-regret: wrong schema")
    require(raw["registration_sha256"] == PINNED_SHA256[FOLLOWUP_CONFIG], "placement-regret: registration mismatch")
    require(
        (raw["ttft_target_ns"], raw["tpot_target_ns"], raw["projected_phase_cap"])
        == (TTFT_TARGET_NS, TPOT_TARGET_NS, PHASE_CAP),
        "placement-regret: wrong targets or phase cap",
    )
    require(len(raw["samples"]) == 6, "placement-regret: expected 6 samples")

    def verify_evaluation(
        ev: dict[str, object],
        arrival_expected: int,
        expected_output_len: int | None,
        label: str,
    ) -> int:
        outcome = ev["outcome"]
        status = outcome["status"]
        arr_ns = outcome["arrival_ns"]
        first_ns = outcome["first_ns"]
        last_ns = outcome["last_ns"]
        emitted = outcome["emitted"]
        require(
            status in ("completed", "rejected", "decode_capacity_failure")
            and (outcome["placement"] is None) == (status == "rejected")
            and arr_ns == arrival_expected,
            f"placement-regret {label}: invalid status, placement, or arrival_ns",
        )
        if expected_output_len is not None:
            require(
                0 <= emitted <= expected_output_len
                and (status == "completed") == (emitted == expected_output_len)
                and (status != "rejected" or emitted == 0),
                f"placement-regret {label}: emitted {emitted} disagrees with source output_length {expected_output_len}",
            )
        if emitted == 0:
            require(
                first_ns is None and last_ns is None and ev["observed_ttft_ns"] is None,
                f"placement-regret {label}: zero emitted tokens with non-null timestamps/TTFT",
            )
            obs_ttft = None
        else:
            require(
                first_ns is not None
                and last_ns is not None
                and arr_ns < first_ns <= last_ns
                and (emitted == 1) == (first_ns == last_ns),
                f"placement-regret {label}: inconsistent token timestamps",
            )
            obs_ttft = first_ns - arr_ns
            require(
                ev["observed_ttft_ns"] == obs_ttft,
                f"placement-regret {label}: observed_ttft_ns {ev['observed_ttft_ns']} disagrees with first_ns - arrival_ns ({obs_ttft})",
            )
        expected_on_time = (
            status == "completed"
            and obs_ttft is not None
            and obs_ttft <= TTFT_TARGET_NS
            and (emitted < 2 or (last_ns - first_ns) <= (emitted - 1) * TPOT_TARGET_NS)
        )
        require(
            type(ev["on_time"]) is bool and ev["on_time"] == expected_on_time,
            f"placement-regret {label}: on_time flag {ev['on_time']!r} disagrees with status/TTFT/TPOT ({expected_on_time!r})",
        )
        require(obs_ttft is not None, f"placement-regret {label}: missing observed_ttft_ns")
        return obs_ttft

    out = []
    for sample in raw["samples"]:
        case = sample["case"]
        require(case is not None and case["forced_reference_matches"] is True, "placement-regret: missing case")
        cands = case["candidates"]
        require(len(cands) == 2, "placement-regret: expected 2 local candidates")
        branches = {b["candidate_index"]: b for b in case["branches"]}
        require(set(branches) == {0, 1}, "placement-regret: expected branches 0 and 1")
        nom_idx = case["reference_candidate_index"]
        require(nom_idx in (0, 1), "placement-regret: invalid reference_candidate_index")
        alt_idx = 1 - nom_idx

        expected_output_len = None
        if arrivals_by_trace is not None:
            trace_arr = arrivals_by_trace[sample["trace"]]
            rid = case["request_id"]
            require(rid in trace_arr, f"placement-regret: unknown request_id {rid}")
            src_ts, expected_output_len = trace_arr[rid]
            require(
                case["source_arrival_ms"] == src_ts,
                f"placement-regret req {rid}: source_arrival_ms disagrees with pinned trace",
            )

        case_label = f"{sample['trace']} req {case['request_id']}"
        verify_evaluation(case["reference"], case["replay_arrival_ns"], expected_output_len, f"{case_label} reference")
        b_a, b_b = branches[0], branches[1]
        a_ttft = verify_evaluation(b_a["evaluation"], case["replay_arrival_ns"], expected_output_len, f"{case_label} branch 0")
        b_ttft = verify_evaluation(b_b["evaluation"], case["replay_arrival_ns"], expected_output_len, f"{case_label} branch 1")
        require(
            case["reference"] == branches[nom_idx]["evaluation"],
            f"placement-regret {case_label}: reference evaluation disagrees with forced reference branch",
        )
        min_ttft = min(a_ttft, b_ttft)
        for b_idx, br_ttft in ((0, a_ttft), (1, b_ttft)):
            require(
                branches[b_idx]["regret_ns"] == br_ttft - min_ttft,
                f"placement-regret {case_label} branch {b_idx}: regret_ns disagrees with observed_ttft_ns - min_ttft_ns",
            )
        nom_ttft = branches[nom_idx]["evaluation"]["observed_ttft_ns"]
        require(
            case["reference_regret_ns"] == nom_ttft - min_ttft,
            f"placement-regret {case_label}: reference_regret_ns disagrees with forced TTFTs",
        )
        ref_other = branches[nom_idx]["measured_other_on_time"]
        ref_active = branches[nom_idx]["active_on_time"]
        require(
            not ref_other["gained_ids"]
            and not ref_other["lost_ids"]
            and ref_other["net"] == 0
            and not ref_active["gained_ids"]
            and not ref_active["lost_ids"]
            and ref_active["net"] == 0,
            f"placement-regret {case_label}: reference branch should have zero gained/lost on-time IDs",
        )
        other = branches[alt_idx]["measured_other_on_time"]
        active = branches[alt_idx]["active_on_time"]
        require(
            other["net"] == len(other["gained_ids"]) - len(other["lost_ids"])
            and active["net"] == len(active["gained_ids"]) - len(active["lost_ids"]),
            "placement-regret: net on-time counts disagree with gained/lost IDs",
        )
        out.append(
            {
                "trace": sample["trace"],
                "reset_block": sample["reset_block"],
                "measured_offered": sample["measured_offered"],
                "request_id": case["request_id"],
                "source_arrival_ms": case["source_arrival_ms"],
                "local_prefix_blocks_a_b": case["local_prefix_blocks_a_b"],
                "nominal_worker": cands[nom_idx]["placement"]["worker"],
                "forced_a_ttft_ms": round(a_ttft / MS, 3),
                "forced_b_ttft_ms": round(b_ttft / MS, 3),
                "forced_a_on_time": b_a["evaluation"]["on_time"],
                "forced_b_on_time": b_b["evaluation"]["on_time"],
                "nominal_regret_ms": round(case["reference_regret_ns"] / MS, 3),
                "other_gained": len(other["gained_ids"]),
                "other_lost": len(other["lost_ids"]),
                "other_net": other["net"],
                "active_net": active["net"],
                "active_count": len(case["active_at_decision_ids"]),
            }
        )
    return out


# ---------------------------------------------------------------------------
# Overlap source-queue ladder (destination-overlap + source-queue forced & paired)
# ---------------------------------------------------------------------------

def fmt_placement(pl: dict[str, object]) -> str:
    return f"{pl['worker']}/{pl['prefix_blocks']}"


def parse_overlap_source(
    forced_text: str,
    paired_text: str,
    overlap_forced_text: str,
    root: Path = ROOT,
) -> dict[str, object]:
    overlap_source_cfg = tomllib.loads((root / OVERLAP_SOURCE_CONFIG).read_text(encoding="utf-8"))
    pinned_level_ends = {
        str(lvl["name"]): int(lvl["source_busy_end_ns"]) for lvl in overlap_source_cfg["level"]
    }
    require(
        pinned_level_ends == {"original": 6126200486, "two_fifths": 6586934832, "four_fifths": 7046934832},
        f"overlap-source-v1.toml: unexpected pinned level values {pinned_level_ends}",
    )

    overlap_forced = json.loads(overlap_forced_text)
    require(
        overlap_forced["registration_sha256"] == PINNED_SHA256[OVERLAP_CONFIG]
        and overlap_forced["stage"] == "forced",
        "overlap-forced.json: registration or stage mismatch",
    )
    require(
        len(overlap_forced["cells"]) == 18,
        f"overlap-forced.json: expected 18 cells, got {len(overlap_forced['cells'])}",
    )

    forced = json.loads(forced_text)
    paired = json.loads(paired_text)
    pin = PINNED_SHA256[OVERLAP_SOURCE_CONFIG]
    require(forced["registration_sha256"] == pin and forced["stage"] == "source-forced", "source-forced mismatch")
    require(paired["registration_sha256"] == pin and paired["stage"] == "source-paired", "source-paired mismatch")
    require(len(forced["cells"]) == 54 and len(paired["cells"]) == 54, "expected 54 overlap-source cells")

    # Cross-check destination-overlap forced 18 cells identically against source-forced original level
    original_replays = [c["replay"] for c in forced["cells"] if c["source_level"] == "original"]
    require(
        len(original_replays) == 18 and overlap_forced["cells"] == original_replays,
        "overlap-forced.json disagrees with original level in overlap-source-forced.json",
    )

    def check_overlap_ledger_row(row: dict[str, object], label: str) -> tuple[int | None, float | None, bool]:
        status = row["status"]
        emitted = row["emitted"]
        arr_ns = row["arrival_ns"]
        first_ns = row["first_ns"]
        last_ns = row["last_ns"]
        require(
            status in ("completed", "rejected", "decode_capacity_failure")
            and (row["placement"] is None) == (status == "rejected")
            and emitted >= 0
            and (status != "rejected" or emitted == 0),
            f"{label}: invalid ledger status/placement/emitted",
        )
        if emitted == 0:
            require(first_ns is None and last_ns is None, f"{label}: zero emitted with non-null timestamps")
            ttft = None
            tpot = None
        else:
            require(
                first_ns is not None
                and last_ns is not None
                and arr_ns < first_ns <= last_ns
                and (emitted == 1) == (first_ns == last_ns),
                f"{label}: invalid token timestamps",
            )
            ttft = first_ns - arr_ns
            tpot = (last_ns - first_ns) / (emitted - 1) if emitted >= 2 else None
        on_time = (
            status == "completed"
            and ttft is not None
            and ttft <= TTFT_TARGET_NS
            and (emitted < 2 or (last_ns - first_ns) <= (emitted - 1) * TPOT_TARGET_NS)
        )
        return ttft, tpot, on_time

    def count_block_received_bytes(run_obj: dict[str, object]) -> int:
        return sum(
            1
            for _, ev in run_obj["events"]
            if isinstance(ev, dict) and "BlockReceived" in ev
        ) * BLOCK_BYTES

    cells = []
    raw_cell_metrics: list[dict[str, object]] = []
    for cell_idx, (cf, cp) in enumerate(zip(forced["cells"], paired["cells"], strict=True)):
        rf = cf["replay"]
        rp = cp["replay"]
        w = rp["witness"]
        src_level = cf["source_level"]
        require(src_level in pinned_level_ends, f"overlap-source cell {cell_idx}: unknown source_level {src_level!r}")
        expected_busy_end = pinned_level_ends[src_level]
        require(
            cf["source_busy_end_ns"] == expected_busy_end and cp["source_busy_end_ns"] == expected_busy_end,
            f"overlap-source cell {cell_idx} ({src_level}): source_busy_end_ns "
            f"(forced={cf['source_busy_end_ns']}, paired={cp['source_busy_end_ns']}) "
            f"disagrees with pinned {OVERLAP_SOURCE_CONFIG} ({expected_busy_end})",
        )
        require(
            cf["source_level"] == cp["source_level"]
            and cf["probe_id"] == cp["probe_id"]
            and cf["neighbor_id"] == cp["neighbor_id"]
            and rf["busy_prompt_tokens"] == w["busy_prompt_tokens"]
            and rf["rate_bytes_per_second"] == w["rate_bytes_per_second"]
            and rf["overlap_category"] == w["overlap_category"],
            "source-forced and source-paired cell alignment mismatch",
        )
        comp = rf["comparison"]
        co = cf["comparison_and_outcomes"]

        require(
            len(rf["branches"]) == 14 and len(cp["probe_alternatives"]) == 14,
            "overlap-source: expected 14 forced branches per cell",
        )
        alt_by_key = {
            (a["placement"]["worker"], a["placement"]["prefix_blocks"]): a
            for a in cp["probe_alternatives"]
        }
        require(len(alt_by_key) == 14, "overlap-source: duplicate probe_alternatives placement")

        # Verify reference run drain bytes equal BlockReceived event count * 64 MiB
        ref_run = rf["reference"]
        require(
            count_block_received_bytes(ref_run) == ref_run["ledger"]["delivered_bytes"],
            f"overlap-source cell {cell_idx}: reference delivered_bytes disagrees with BlockReceived count",
        )

        probe_id_str = str(cf["probe_id"])
        branch_rows = []
        forced_ttft_by_key: dict[tuple[str, int], int] = {}
        for br, bo in zip(rf["branches"], co["branch_outcomes"], strict=True):
            pl = br["forced"]
            key = (pl["worker"], pl["prefix_blocks"])
            alt = alt_by_key[key]
            b_label = f"overlap-source cell {cell_idx} {fmt_placement(pl)}"
            br_run = br["run"]
            require(
                count_block_received_bytes(br_run) == br_run["ledger"]["delivered_bytes"],
                f"{b_label}: drain bytes {br_run['ledger']['delivered_bytes']} disagree with BlockReceived event count",
            )
            br_rows = br_run["ledger"]["rows"]
            for rid_s, row_obj in br_rows.items():
                check_overlap_ledger_row(row_obj, f"{b_label} req {rid_s}")
            focal_row = br_rows[probe_id_str]
            f_ttft, f_tpot, f_on_time = check_overlap_ledger_row(focal_row, f"{b_label} focal")
            require(
                br["focal_ttft_ns"] == f_ttft and alt["forced_ttft_ns"] == f_ttft,
                f"{b_label}: forced TTFT disagrees with branch ledger or paired audit",
            )
            require(
                bo["forced"] == pl
                and bo["focal_status"] == focal_row["status"]
                and type(bo["focal_on_time"]) is bool
                and bo["focal_on_time"] == f_on_time,
                f"{b_label}: branch_outcomes focal status or on_time disagrees with branch ledger",
            )
            if f_tpot is None:
                require(bo["focal_tpot_ns"] is None, f"{b_label}: expected null focal_tpot_ns")
            else:
                require(
                    bo["focal_tpot_ns"] is not None
                    and math.isclose(bo["focal_tpot_ns"], f_tpot, rel_tol=1e-12, abs_tol=1e-9),
                    f"{b_label}: focal_tpot_ns disagrees with branch ledger",
                )
            forced_ttft_by_key[key] = br["focal_ttft_ns"]
            branch_rows.append(
                {
                    "label": fmt_placement(pl),
                    "worker": pl["worker"],
                    "cut": pl["prefix_blocks"],
                    "forced_ttft_ms": round(br["focal_ttft_ns"] / MS, 3),
                    "budgeted_pred_ms": round(alt["budgeted_predicted_ttft_ns"] / MS, 3)
                    if alt["budgeted_predicted_ttft_ns"] is not None
                    else None,
                    "focal_mib": br["focal_received_bytes"] // MIB,
                    "drain_mib": br_run["ledger"]["delivered_bytes"] // MIB,
                }
            )

        min_forced_ttft = min(forced_ttft_by_key.values())
        require(
            comp["fastest_ttft_ns"] == min_forced_ttft
            and len(comp["fastest_placements"]) >= 1
            and all(
                forced_ttft_by_key[(fp["worker"], fp["prefix_blocks"])] == min_forced_ttft
                for fp in comp["fastest_placements"]
            ),
            f"overlap-source cell {cell_idx}: comparison fastest_ttft_ns/fastest_placements disagree with branches",
        )

        # Verify paired arms: drain bytes, ledger rows (TTFT/TPOT/on_time), and forecast menu consistency
        probe_m = next(m for m in rp["measured"] if m["id"] == cp["probe_id"])
        for arm in ("longest", "budgeted"):
            arm_obj = rp[arm]
            arm_run = arm_obj["run"]
            arm_blk_bytes = count_block_received_bytes(arm_run)
            require(
                arm_blk_bytes == arm_run["ledger"]["delivered_bytes"] == arm_obj["drain_received_bytes"],
                f"overlap-source cell {cell_idx} {arm}: drain_received_bytes disagrees with BlockReceived count or ledger",
            )
            arm_rows = arm_run["ledger"]["rows"]
            for m in rp["measured"]:
                rid_s = str(m["id"])
                r_ttft, r_tpot, r_on_time = check_overlap_ledger_row(
                    arm_rows[rid_s], f"overlap-source cell {cell_idx} {arm} req {rid_s}"
                )
                ma = m[arm]
                require(
                    ma["status"] == arm_rows[rid_s]["status"]
                    and ma["ttft_ns"] == r_ttft
                    and type(ma["on_time"]) is bool
                    and ma["on_time"] == r_on_time,
                    f"overlap-source cell {cell_idx} {arm} req {rid_s}: measured status/ttft/on_time disagrees with ledger",
                )
                if r_tpot is None:
                    require(ma["tpot_ns"] is None, f"overlap-source cell {cell_idx} {arm} req {rid_s}: expected null tpot_ns")
                else:
                    require(
                        ma["tpot_ns"] is not None
                        and math.isclose(ma["tpot_ns"], r_tpot, rel_tol=1e-12, abs_tol=1e-9),
                        f"overlap-source cell {cell_idx} {arm} req {rid_s}: measured tpot_ns disagrees with ledger",
                    )

            probe_dec_idx = next(idx for idx, d in enumerate(arm_run["decisions"]) if d["id"] == cp["probe_id"])
            fc = arm_obj["forecasts"][probe_dec_idx]
            require(fc is not None and len(fc["scores"]) > 0, f"overlap-source cell {cell_idx} {arm}: missing probe forecast")
            score_map = {(s["worker"], s["total_prefix_blocks"]): s["predicted_ttft_ns"] for s in fc["scores"]}
            require(len(score_map) == len(fc["scores"]), f"overlap-source cell {cell_idx} {arm}: duplicate probe score key")
            chosen_pl = probe_m[arm]["placement"]
            chosen_key = (chosen_pl["worker"], chosen_pl["prefix_blocks"])
            require(
                chosen_key in score_map
                and probe_m[arm]["predicted_ttft_ns"] == score_map[chosen_key]
                and probe_m[arm]["predicted_ttft_ns"] == min(score_map.values()),
                f"overlap-source cell {cell_idx} {arm}: chosen predicted_ttft_ns ({probe_m[arm]['predicted_ttft_ns']}) "
                f"disagrees with menu minimum ({min(score_map.values())}) or forecast entry",
            )
            for alt_key, alt in alt_by_key.items():
                alt_pred = alt[f"{arm}_predicted_ttft_ns"]
                if alt_key in score_map:
                    require(
                        alt_pred == score_map[alt_key],
                        f"overlap-source cell {cell_idx} {arm} {alt_key}: probe_alternatives forecast ({alt_pred}) "
                        f"disagrees with arm forecast score ({score_map[alt_key]})",
                    )
                else:
                    require(
                        alt_pred is None,
                        f"overlap-source cell {cell_idx} {arm} {alt_key}: unexpected non-null probe_alternatives forecast",
                    )

        # Shared placements between longest and budgeted arms must carry identical predicted TTFTs
        shared_keys = set()
        for alt_key, alt in alt_by_key.items():
            l_pred = alt["longest_predicted_ttft_ns"]
            b_pred = alt["budgeted_predicted_ttft_ns"]
            require(b_pred is not None, f"overlap-source cell {cell_idx} {alt_key}: budgeted_predicted_ttft_ns is null")
            if l_pred is not None:
                shared_keys.add(alt_key)
                require(
                    l_pred == b_pred,
                    f"overlap-source cell {cell_idx} {alt_key}: longest_predicted_ttft_ns ({l_pred}) "
                    f"disagrees with budgeted_predicted_ttft_ns ({b_pred}) on shared placement",
                )
        require(
            shared_keys == {("A", 12), ("B", 0), ("B", 12)},
            f"overlap-source cell {cell_idx}: unexpected shared longest/budgeted placements {sorted(shared_keys)}",
        )

        for m in rp["measured"]:
            require(
                m["ttft_change_ns"] == m["budgeted"]["ttft_ns"] - m["longest"]["ttft_ns"]
                and math.isclose(
                    m["tpot_change_ns"],
                    m["budgeted"]["tpot_ns"] - m["longest"]["tpot_ns"],
                    rel_tol=1e-12,
                    abs_tol=1e-9,
                ),
                f"overlap-source cell {cell_idx} req {m['id']}: measured TTFT/TPOT change disagrees with arms",
            )
        expected_gains = [m["id"] for m in rp["measured"] if m["budgeted"]["on_time"] and not m["longest"]["on_time"]]
        expected_losses = [m["id"] for m in rp["measured"] if m["longest"]["on_time"] and not m["budgeted"]["on_time"]]
        require(
            rp["on_time_gain_ids"] == expected_gains
            and rp["on_time_loss_ids"] == expected_losses
            and rp["on_time_delta"] == len(expected_gains) - len(expected_losses),
            f"overlap-source cell {cell_idx}: on-time gain/loss IDs disagree with measured rows",
        )

        l_pl = probe_m["longest"]["placement"]
        b_pl = probe_m["budgeted"]["placement"]
        l_key = (l_pl["worker"], l_pl["prefix_blocks"])
        b_key = (b_pl["worker"], b_pl["prefix_blocks"])
        require(
            cp["forced_ttft_change_for_chosen_placements_ns"]
            == forced_ttft_by_key[b_key] - forced_ttft_by_key[l_key],
            "overlap-source: forced_ttft_change_for_chosen_placements_ns disagrees with forced branches",
        )
        require(
            rp["drain_received_bytes_change"]
            == rp["budgeted"]["drain_received_bytes"] - rp["longest"]["drain_received_bytes"],
            "overlap-source: drain_received_bytes_change disagrees with arm totals",
        )
        require(
            rp["probe_ttft_change_ns"] == probe_m["budgeted"]["ttft_ns"] - probe_m["longest"]["ttft_ns"],
            "overlap-source: probe_ttft_change_ns disagrees with arm TTFTs",
        )
        fastest_pl = comp["fastest_placements"][0]
        is_interior_winner = fastest_pl["worker"] == "B" and 1 <= fastest_pl["prefix_blocks"] <= 11
        forced_b_cut_drain = next(
            b["drain_mib"]
            for b in branch_rows
            if b["worker"] == b_pl["worker"] and b["cut"] == b_pl["prefix_blocks"]
        )

        # Fastest endpoint among {A/12, B/0, B/12}
        a12_ms = next(b["forced_ttft_ms"] for b in branch_rows if b["worker"] == "A" and b["cut"] == 12)
        b0_ms = next(b["forced_ttft_ms"] for b in branch_rows if b["worker"] == "B" and b["cut"] == 0)
        b12_ms = next(b["forced_ttft_ms"] for b in branch_rows if b["worker"] == "B" and b["cut"] == 12)
        best_endpoint_ms = min(a12_ms, b0_ms, b12_ms)
        margin_vs_best_endpoint_ms = round(best_endpoint_ms - (comp["fastest_ttft_ns"] / MS), 3)

        raw_cell_metrics.append(
            {
                "source_level": cf["source_level"],
                "overlap": w["overlap_category"],
                "in_primary_slice": bool(cp["in_primary_slice"]),
                "offered": len(rp["measured"]),
                "probe_ttft_change_ns": rp["probe_ttft_change_ns"],
                "longest_drain": rp["longest"]["drain_received_bytes"],
                "budgeted_drain": rp["budgeted"]["drain_received_bytes"],
                "drain_change": rp["drain_received_bytes_change"],
                "longest_on_time": sum(1 for m in rp["measured"] if m["longest"]["on_time"]),
                "budgeted_on_time": sum(1 for m in rp["measured"] if m["budgeted"]["on_time"]),
                "on_time_gains": len(rp["on_time_gain_ids"]),
                "on_time_losses": len(rp["on_time_loss_ids"]),
            }
        )

        cells.append(
            {
                "source_level": cf["source_level"],
                "source_busy_after_probe_ms": round((cf["source_busy_end_ns"] - 5_000 * MS) / MS, 3),
                "busy_prompt_tokens": w["busy_prompt_tokens"],
                "rate_bytes_per_second": w["rate_bytes_per_second"],
                "rate_gib_s": round(w["rate_bytes_per_second"] / GIB, 3),
                "overlap_category": w["overlap_category"],
                "covered_b_cuts": w["covered_b_cuts"],
                "b_busy_after_probe_ms": round((w["reference_busy_end_ns"] - 5_000 * MS) / MS, 3),
                "in_primary_slice": cp["in_primary_slice"],
                "probe_id": cp["probe_id"],
                "neighbor_id": cp["neighbor_id"],
                "fastest_label": fmt_placement(fastest_pl),
                "fastest_ttft_ms": round(comp["fastest_ttft_ns"] / MS, 3),
                "is_interior_winner": is_interior_winner,
                "practical_global_win": co["practical_global_interior_win"],
                "margin_vs_best_endpoint_ms": margin_vs_best_endpoint_ms,
                "reference_label": fmt_placement(rf["verified_reference_placement"]),
                "branches": branch_rows,
                "paired": {
                    "longest_label": fmt_placement(l_pl),
                    "budgeted_label": fmt_placement(b_pl),
                    "changed": rp["probe_ttft_change_ns"] != 0,
                    "budgeted_strict_interior": rp["budgeted_strict_interior_probe"],
                    "longest_pred_ms": round(probe_m["longest"]["predicted_ttft_ns"] / MS, 3),
                    "budgeted_pred_ms": round(probe_m["budgeted"]["predicted_ttft_ns"] / MS, 3),
                    "longest_ttft_ms": round(probe_m["longest"]["ttft_ns"] / MS, 3),
                    "budgeted_ttft_ms": round(probe_m["budgeted"]["ttft_ns"] / MS, 3),
                    "probe_ttft_change_ms": round(rp["probe_ttft_change_ns"] / MS, 3),
                    "probe_tpot_change_ms": round(probe_m["tpot_change_ns"] / MS, 3),
                    "forced_ttft_change_ms": round(cp["forced_ttft_change_for_chosen_placements_ns"] / MS, 3),
                    "forced_budgeted_cut_drain_mib": forced_b_cut_drain,
                    "longest_drain_mib": rp["longest"]["drain_received_bytes"] // MIB,
                    "budgeted_drain_mib": rp["budgeted"]["drain_received_bytes"] // MIB,
                    "drain_change_mib": rp["drain_received_bytes_change"] // MIB,
                    "neighbor_p95_change_ms": round(rp["neighbor_p95_gap_change_ns"] / MS, 3),
                    "neighbor_max_change_ms": round(rp["neighbor_max_gap_change_ns"] / MS, 3),
                    "on_time_delta": rp["on_time_delta"],
                },
            }
        )

    def verify_slice_rollup(label: str, s: dict[str, object], subset: list[dict[str, object]]) -> None:
        m = s["metrics"]
        n_cells = len(subset)
        require(m["cells"] == n_cells and n_cells > 0, f"overlap-source {label}: cell count mismatch")
        require(m["offered"] == sum(x["offered"] for x in subset), f"overlap-source {label}: offered mismatch")
        wins = sum(x["probe_ttft_change_ns"] < 0 for x in subset)
        ties = sum(x["probe_ttft_change_ns"] == 0 for x in subset)
        losses = sum(x["probe_ttft_change_ns"] > 0 for x in subset)
        require(
            m["probe_ttft_wins_ties_losses_missing"] == [wins, ties, losses, 0],
            f"overlap-source {label}: win/tie/loss counts disagree with cells",
        )
        ttft_sum = sum(x["probe_ttft_change_ns"] for x in subset)
        require(
            m["probe_ttft_change_sum_ns"] == ttft_sum
            and math.isclose(m["mean_probe_ttft_change_ns"], ttft_sum / n_cells, rel_tol=1e-12, abs_tol=1e-6),
            f"overlap-source {label}: mean TTFT change disagrees with cells",
        )
        l_drain = sum(x["longest_drain"] for x in subset)
        b_drain = sum(x["budgeted_drain"] for x in subset)
        require(
            m["longest"]["drain_received_bytes"] == l_drain
            and m["budgeted"]["drain_received_bytes"] == b_drain
            and m["drain_received_bytes_change"] == b_drain - l_drain,
            f"overlap-source {label}: drain bytes disagree with cells",
        )
        require(
            m["longest"]["on_time"] == sum(x["longest_on_time"] for x in subset)
            and m["budgeted"]["on_time"] == sum(x["budgeted_on_time"] for x in subset)
            and m["on_time_gains"] == sum(x["on_time_gains"] for x in subset)
            and m["on_time_losses"] == sum(x["on_time_losses"] for x in subset),
            f"overlap-source {label}: on-time counts disagree with cells",
        )

    def summarize_slice(label: str, s: dict[str, object], subset: list[dict[str, object]]) -> dict[str, object]:
        verify_slice_rollup(label, s, subset)
        m = s["metrics"]
        return {
            "label": label,
            "cells": m["cells"],
            "offered": m["offered"],
            "wins": m["probe_ttft_wins_ties_losses_missing"][0],
            "ties": m["probe_ttft_wins_ties_losses_missing"][1],
            "losses": m["probe_ttft_wins_ties_losses_missing"][2],
            "mean_ttft_change_ms": round(m["mean_probe_ttft_change_ns"] / MS, 3),
            "mean_tpot_change_ms": round(m["mean_probe_tpot_change_ns"] / MS, 3),
            "on_time": m["longest"]["on_time"],
            "goodput_rps": round(m["longest"]["goodput_per_second"], 3),
            "longest_drain_mib": m["longest"]["drain_received_bytes"] // MIB,
            "budgeted_drain_mib": m["budgeted"]["drain_received_bytes"] // MIB,
            "drain_change_mib": m["drain_received_bytes_change"] // MIB,
            "mean_drain_change_mib": round((m["drain_received_bytes_change"] / MIB) / m["cells"], 3),
            "longest_phases": s["longest_counts"]["projected_phases"],
            "budgeted_phases": s["budgeted_counts"]["projected_phases"],
            "longest_max_phases": s["longest_counts"]["max_phases_per_arrival"],
            "budgeted_max_phases": s["budgeted_counts"]["max_phases_per_arrival"],
        }

    slices = [
        summarize_slice(
            f"{row['source_level']} / {row['overlap']}",
            row["summary"],
            [x for x in raw_cell_metrics if x["source_level"] == row["source_level"] and x["overlap"] == row["overlap"]],
        )
        for row in paired["by_level_and_overlap"]
    ]
    rollup = {
        "baseline": summarize_slice(
            "Original-ID baseline (18 cells)",
            paired["baseline"],
            [x for x in raw_cell_metrics if x["source_level"] == "original"],
        ),
        "primary_slice": summarize_slice(
            "Elevated some (primary, 18 cells)",
            paired["primary_slice"],
            [x for x in raw_cell_metrics if x["in_primary_slice"]],
        ),
        "grid": summarize_slice("Full grid (54 cells)", paired["grid"], raw_cell_metrics),
    }
    return {
        "cells": cells,
        "slices": slices,
        "rollup": rollup,
        "verdict": paired["verdict"],
    }


# ---------------------------------------------------------------------------
# Designed 288-run A100 policy atlas
# ---------------------------------------------------------------------------

def parse_designed(raw_text: str) -> dict[str, object]:
    raw = json.loads(raw_text)
    require(raw["registration_sha256"] == PINNED_SHA256[FOLLOWUP_CONFIG], "designed: registration mismatch")
    require(raw["measurement_ns"] == {"start": DESIGNED_PROBE_NS, "end": DESIGNED_END_NS}, "designed: wrong window")
    require((raw["ttft_target_ns"], raw["tpot_target_ns"]) == (TTFT_TARGET_NS, TPOT_TARGET_NS), "designed: wrong targets")
    require(len(raw["runs"]) == 288, f"designed: expected 288 runs, got {len(raw['runs'])}")

    expected = set(itertools.product(DESIGNED_SEEDS, DESIGNED_RATES, DESIGNED_TRAFFIC, *MATRIX_LEVELS))
    cases: dict[tuple[object, ...], tuple[dict[str, object], dict[int, int], set[int]]] = {}
    initial_digest = raw["runs"][0]["initial_state_sha256"] if raw["runs"] else ""
    require(
        isinstance(initial_digest, str)
        and len(initial_digest) == 64
        and all(ch in "0123456789abcdef" for ch in initial_digest),
        f"designed: invalid initial_state_sha256 {initial_digest!r}",
    )
    total_decisions = 0
    total_interior = 0
    total_ttft_misses = 0
    total_fallbacks = 0

    for run in raw["runs"]:
        key = (
            run["seed"],
            run["link_bytes_per_second"],
            run["traffic"],
            run["policy"]["menu"],
            run["policy"]["compute"],
            run["policy"]["link"],
        )
        require(key in expected and key not in cases, f"designed: unexpected or duplicate cell {key}")
        seed, _rate, traffic, pol_menu, pol_compute, _pol_link = key
        order = DESIGNED_SEEDS[seed]
        require(
            run["initial_state_sha256"] == initial_digest,
            f"designed {key}: initial_state_sha256 disagrees across runs",
        )
        rows = dict(run["ledger"])
        require([i for i, _ in run["ledger"]] == list(range(1, 17)), f"designed {key}: wrong ledger IDs/order")
        require([r["arrival_ns"] for r in rows.values()] == DESIGNED_TICKS, f"designed {key}: wrong arrival ticks")
        require(
            [i for i, r in rows.items() if DESIGNED_PROBE_NS <= r["arrival_ns"] < DESIGNED_END_NS]
            == list(DESIGNED_MEASURED),
            f"designed {key}: wrong measured IDs",
        )
        ttft: dict[int, int] = {}
        on_time: set[int] = set()
        for i, row in rows.items():
            tick, first, last, n = row["arrival_ns"], row["first_ns"], row["last_ns"], row["emitted"]
            status = row["status"]
            require(
                status in ("completed", "rejected", "decode_capacity_failure")
                and (status == "rejected") == (row["placement"] is None)
                and 0 <= n <= DESIGNED_TOKENS[i - 1]
                and (status == "completed") == (n == DESIGNED_TOKENS[i - 1])
                and (status != "rejected" or n == 0),
                f"designed {key} req {i}: invalid status/placement/emitted accounting",
            )
            if n:
                require(
                    first is not None
                    and last is not None
                    and tick < first <= last
                    and (n == 1) == (first == last),
                    f"designed {key} req {i}: invalid token ticks",
                )
            else:
                require(first is None and last is None, f"designed {key} req {i}: non-null ticks for zero emitted")
            if i not in DESIGNED_MEASURED:
                continue
            if n:
                ttft[i] = first - tick
            miss_ttft = (not n) or (ttft[i] > TTFT_TARGET_NS)
            miss_tpot = n > 1 and (last - first) > TPOT_TARGET_NS * (n - 1)
            total_ttft_misses += int(miss_ttft)
            if status == "completed" and not (miss_ttft or miss_tpot):
                on_time.add(i)

        neighbor = run["neighbor_token_ns"]
        require(
            len(neighbor) == rows[7]["emitted"]
            and sum(t < DESIGNED_PROBE_NS for t in neighbor) > 0
            and neighbor[0] == rows[7]["first_ns"]
            and neighbor[-1] == rows[7]["last_ns"]
            and all(a < b for a, b in itertools.pairwise(neighbor)),
            f"designed {key}: neighbor token accounting or order invalid",
        )
        gaps = [b - a for a, b in itertools.pairwise(neighbor) if b >= DESIGNED_PROBE_NS]

        setup_family = {"no-injection": None, "independent": 4, "joinable": order[0]}[traffic]
        physical: dict[tuple[int, int], int] = {}
        previous = DESIGNED_PROBE_NS
        for tick, dest, block in run["receipts"]:
            require(bool(block), f"designed {key}: empty physical receipt block")
            family = block[0] // 100
            cut = len(block)
            require(
                dest == "B"
                and 1 <= family <= 4
                and 1 <= cut <= 12
                and block == list(range(family * 100 + 1, family * 100 + 1 + cut))
                and previous <= tick
                and (family, cut) not in physical,
                f"designed {key}: unexpected physical receipt ({tick}, {dest}, {block})",
            )
            physical[(family, cut)] = tick
            previous = tick
        setup = {blk: tick for blk, tick in physical.items() if blk[0] == setup_family}
        expected_setup_blocks = 12 if setup_family is not None else 0
        require(
            len(setup) == expected_setup_blocks and len(set(setup.values())) <= 1,
            f"designed {key}: wrong setup receipts (got {len(setup)} blocks, expected {expected_setup_blocks})",
        )
        routed = set(physical) - set(setup)
        require(
            len(setup) * BLOCK_BYTES == run["injected_delivered_bytes"]
            and len(routed) * BLOCK_BYTES == run["routed_delivered_bytes"],
            f"designed {key}: physical receipt bytes (setup={len(setup) * BLOCK_BYTES}, routed={len(routed) * BLOCK_BYTES}) "
            f"disagree with JSON (injected={run['injected_delivered_bytes']}, routed={run['routed_delivered_bytes']})",
        )

        forecasts = run["forecasts"]
        decisions = run["decisions"]
        require(
            [f["request_id"] for f in forecasts] == list(DESIGNED_MEASURED)
            and [d["request_id"] for d in decisions] == list(DESIGNED_MEASURED),
            f"designed {key}: wrong measured forecast/decision request IDs",
        )
        labels = []
        claimed: set[tuple[int, int]] = set()
        for i, f, d in zip(DESIGNED_MEASURED, forecasts, decisions, strict=True):
            total_decisions += 1
            family = order[(i - 8) // 3]
            cuts = f["feasible_remote_cuts"]
            require(
                len(cuts) == 2
                and not cuts[0]
                and cuts[1] == sorted(set(cuts[1]))
                and all(1 <= k <= 12 for k in cuts[1]),
                f"designed {key} req {i}: invalid feasible_remote_cuts",
            )
            w, placed = f["winner"], d["placement"]
            require(
                placed == rows[i]["placement"]
                and placed == ([w["worker"], w["action"]] if w else None),
                f"designed {key} req {i}: winner placement disagrees with ledger/decision",
            )
            phases, fallback = f["projected_phases"], f["fell_back_to_serial"]
            expected_candidates = 2 + (len(cuts[1]) if pol_menu == "budgeted" else int(bool(cuts[1])))
            require(
                (f["candidate_count"] == expected_candidates if w else f["candidate_count"] == 0)
                and 0 <= phases <= PHASE_CAP
                and (not fallback or phases == PHASE_CAP)
                and (pol_compute != "serial" or phases == 0),
                f"designed {key} req {i}: invalid scoring work accounting",
            )
            total_fallbacks += int(fallback)
            new_bytes = d["new_copy_bytes"]
            joins = d["joined_batches"]
            require(
                bool(joins) == bool(d["joined_remaining_bytes"]),
                f"designed {key} req {i}: join accounting mismatch",
            )
            if w is None:
                labels.append("none")
                require(not (new_bytes or joins), f"designed {key} req {i}: rejected arrival had copy/join bytes")
                continue
            worker, action = placed
            kind = action["kind"]
            cut = w["total_prefix_blocks"]
            labels.append(f"{worker}/{cut}{'x' if kind == 'transfer' else 'l'}")
            require(new_bytes == w["new_copy_bytes"], f"designed {key} req {i}: forecast byte accounting mismatch")
            if kind != "transfer":
                require(not (new_bytes or joins), f"designed {key} req {i}: non-transfer had copy/join bytes")
                continue
            require(
                worker == "B"
                and cut == action["prefix_blocks"]
                and cut in cuts[1]
                and (pol_menu == "budgeted" or cut == cuts[1][-1]),
                f"designed {key} req {i}: invalid selected transfer cut",
            )
            if cut < cuts[1][-1]:
                total_interior += 1
            pending = {
                blk
                for blk, tick in physical.items()
                if blk[0] == family and blk[1] <= cut and tick > DESIGNED_TICKS[i - 1]
            }
            started = pending & (routed - claimed)
            joined = pending & (claimed | set(setup))
            require(
                len(started) * BLOCK_BYTES == new_bytes and bool(joined) == bool(joins),
                f"designed {key} req {i}: physical receipts disagree with new_copy_bytes or joins",
            )
            require(
                i not in ttft or all(physical[blk] < rows[i]["first_ns"] for blk in pending),
                f"designed {key} req {i}: first token emitted before pending block receipt",
            )
            claimed.update(started)

        require(claimed == routed, f"designed {key}: unattributed routed physical receipts")
        info = {
            "probe_cut": labels[0],
            "on_time": len(on_time),
            "routed_mib": len(routed) * 64,
            "neighbor_p95_gap_ns": p95_nearest(gaps),
        }
        cases[key] = (info, ttft, on_time)

    require(cases.keys() == expected and len(cases) == 288, "designed: expected exact 288 runs")
    require(total_decisions == 2592 and total_interior == 0 and total_fallbacks == 0, "designed: invariant mismatch")

    panels_spec = [
        ("menu", ("budgeted", "longest"), (None, "scheduler-aware", "aware"), "Menu: Budgeted minus Longest (scheduler-aware / aware)"),
        ("compute", ("scheduler-aware", "serial"), ("longest", None, "aware"), "Compute: Scheduler-aware minus Serial (longest / aware)"),
        ("link", ("aware", "nominal"), ("longest", "serial", None), "Link: Aware minus Nominal (longest / serial)"),
    ]
    panels = []
    for factor, (_hi, _lo), fixed_tuple, title in panels_spec:
        axis = MATRIX_FACTORS.index(factor)
        rows_out = []
        for rate in DESIGNED_RATES:
            for traffic in DESIGNED_TRAFFIC:
                base = list(fixed_tuple)
                treat = list(fixed_tuple)
                base[axis], treat[axis] = MATRIX_LEVELS[axis]
                deltas_seed = []
                for seed in DESIGNED_SEEDS:
                    li, lt, ls = cases[(seed, rate, traffic, *base)]
                    ri, rt, rs = cases[(seed, rate, traffic, *treat)]
                    ticks = [rt[i] - lt[i] for i in lt.keys() & rt.keys()]
                    net = len(rs - ls) - len(ls - rs)
                    deltas_seed.append(
                        {
                            "seed": seed,
                            "left_cut": li["probe_cut"],
                            "right_cut": ri["probe_cut"],
                            "net_on_time": net,
                            "delta_goodput_rps": round(net / DESIGNED_SECONDS, 3),
                            "median_ttft_delta_ms": round(statistics.median(ticks) / MS, 3),
                            "p95_ttft_delta_ms": round(p95_nearest(ticks) / MS, 3),
                            "delta_routed_mib": ri["routed_mib"] - li["routed_mib"],
                            "delta_neighbor_p95_ms": round((ri["neighbor_p95_gap_ns"] - li["neighbor_p95_gap_ns"]) / MS, 3),
                        }
                    )
                # Verify all three family ordering seeds (11, 23, 47) collapse to identical deltas
                first = deltas_seed[0]
                for other_seed in deltas_seed[1:]:
                    for fld in (
                        "left_cut",
                        "right_cut",
                        "net_on_time",
                        "delta_goodput_rps",
                        "median_ttft_delta_ms",
                        "p95_ttft_delta_ms",
                        "delta_routed_mib",
                        "delta_neighbor_p95_ms",
                    ):
                        require(
                            other_seed[fld] == first[fld],
                            f"designed {factor} {rate} {traffic}: seed {other_seed['seed']} diverged on {fld}",
                        )
                rows_out.append(
                    {
                        "rate_gib_s": round(rate / GIB, 3),
                        "traffic": traffic,
                        "left_cut": first["left_cut"],
                        "right_cut": first["right_cut"],
                        "net_on_time_min": min(d["net_on_time"] for d in deltas_seed),
                        "net_on_time_max": max(d["net_on_time"] for d in deltas_seed),
                        "delta_goodput_rps": first["delta_goodput_rps"],
                        "median_ttft_delta_ms": first["median_ttft_delta_ms"],
                        "p95_ttft_delta_ms": first["p95_ttft_delta_ms"],
                        "delta_routed_mib": first["delta_routed_mib"],
                        "delta_neighbor_p95_ms": first["delta_neighbor_p95_ms"],
                    }
                )
        panels.append({"factor": factor, "title": title, "cells": rows_out})

    return {
        "total_runs": 288,
        "offered_per_run": 9,
        "measure_seconds": DESIGNED_SECONDS,
        "total_decisions": total_decisions,
        "strict_interior_cuts": total_interior,
        "total_ttft_misses": total_ttft_misses,
        "fallbacks": total_fallbacks,
        "panels": panels,
    }


# ---------------------------------------------------------------------------
# Attributed laptop scoring microbenchmark snapshot (experiments/scoring-results.md)
# ---------------------------------------------------------------------------

def scoring_benchmark_snapshot() -> dict[str, object]:
    """Fixed attributed wall-clock CPU snapshot from experiments/scoring-results.md."""
    return {
        "host": "Intel Core i5-12500H, x86-64 WSL2 Linux 6.18.33.2, Rust 1.99.0 release",
        "affinity": "taskset -c 4 (single-threaded, 7 timed passes after 1 untimed reference pass)",
        "timed_boundary": (
            "Includes scoring offered plans, internal allocations, winner selection, and optimization barrier. "
            "Excludes RouterView construction, trace/profile parsing, replay execution, and reporting."
        ),
        "source_doc": "experiments/scoring-results.md",
        "conversation": {
            "views": 2920,
            "calls_per_arm": 20440,
            "rows": [
                {"policy": "Primary shortest", "group": "serial", "median_us": 0.298, "p95_us": 0.568, "cand_mean": 2.00, "cand_max": 2, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary local", "group": "serial", "median_us": 0.247, "p95_us": 0.536, "cand_mean": 2.00, "cand_max": 2, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary nominal", "group": "serial", "median_us": 0.265, "p95_us": 0.532, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary aware", "group": "serial", "median_us": 0.246, "p95_us": 0.520, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / serial / nominal", "group": "serial", "median_us": 0.274, "p95_us": 0.554, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / serial / aware", "group": "serial", "median_us": 0.258, "p95_us": 0.542, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / scheduler-aware / nominal", "group": "scheduler", "median_us": 3.029, "p95_us": 10.478, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 190.3, "phases_max": 948, "fallbacks": 0},
                {"policy": "Longest / scheduler-aware / aware", "group": "scheduler", "median_us": 2.853, "p95_us": 10.268, "cand_mean": 2.17, "cand_max": 3, "phases_mean": 190.3, "phases_max": 948, "fallbacks": 0},
                {"policy": "Budgeted / serial / nominal", "group": "serial", "median_us": 0.316, "p95_us": 0.962, "cand_mean": 2.73, "cand_max": 16, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Budgeted / serial / aware", "group": "serial", "median_us": 0.279, "p95_us": 0.804, "cand_mean": 2.73, "cand_max": 16, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Budgeted / scheduler-aware / nominal", "group": "scheduler", "median_us": 3.100, "p95_us": 14.949, "cand_mean": 2.73, "cand_max": 16, "phases_mean": 247.3, "phases_max": 3772, "fallbacks": 0},
                {"policy": "Budgeted / scheduler-aware / aware", "group": "scheduler", "median_us": 3.038, "p95_us": 14.796, "cand_mean": 2.73, "cand_max": 16, "phases_mean": 247.3, "phases_max": 3772, "fallbacks": 0},
            ],
        },
        "toolagent": {
            "views": 8238,
            "calls_per_arm": 57666,
            "rows": [
                {"policy": "Primary shortest", "group": "serial", "median_us": 0.540, "p95_us": 1.206, "cand_mean": 1.97, "cand_max": 2, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary local", "group": "serial", "median_us": 0.485, "p95_us": 1.139, "cand_mean": 1.97, "cand_max": 2, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary nominal", "group": "serial", "median_us": 0.490, "p95_us": 1.137, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Primary aware", "group": "serial", "median_us": 0.469, "p95_us": 1.110, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / serial / nominal", "group": "serial", "median_us": 0.500, "p95_us": 1.154, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / serial / aware", "group": "serial", "median_us": 0.484, "p95_us": 1.130, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Longest / scheduler-aware / nominal", "group": "scheduler", "median_us": 5.474, "p95_us": 17.048, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 243.5, "phases_max": 1687, "fallbacks": 0},
                {"policy": "Longest / scheduler-aware / aware", "group": "scheduler", "median_us": 5.306, "p95_us": 16.804, "cand_mean": 2.02, "cand_max": 3, "phases_mean": 243.5, "phases_max": 1687, "fallbacks": 0},
                {"policy": "Budgeted / serial / nominal", "group": "serial", "median_us": 0.560, "p95_us": 1.330, "cand_mean": 2.20, "cand_max": 16, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Budgeted / serial / aware", "group": "serial", "median_us": 0.516, "p95_us": 1.214, "cand_mean": 2.20, "cand_max": 16, "phases_mean": 0.0, "phases_max": 0, "fallbacks": 0},
                {"policy": "Budgeted / scheduler-aware / nominal", "group": "scheduler", "median_us": 5.445, "p95_us": 18.603, "cand_mean": 2.20, "cand_max": 16, "phases_mean": 269.1, "phases_max": 4096, "fallbacks": 2},
                {"policy": "Budgeted / scheduler-aware / aware", "group": "scheduler", "median_us": 5.375, "p95_us": 18.633, "cand_mean": 2.20, "cand_max": 16, "phases_mean": 269.1, "phases_max": 4096, "fallbacks": 2},
            ],
        },
    }


# ---------------------------------------------------------------------------
# Static fallback SVG & CSV generators (zero em dashes, self-contained)
# ---------------------------------------------------------------------------

def render_comparison_svg(branches: list[Branch]) -> str:
    is_trace = branches[0].case == "trace"
    title = (
        "Trace counterfactual: forced branches for tool/agent request 1076"
        if is_trace
        else "Synthetic hand fixture: forced cuts on worker B (not A100)"
    )
    observed = [b.actual_ttft_ns for b in branches]
    step = 5_000 * MS if is_trace else 20 * MS
    require(
        all(b.nominal_ttft_ns == b.aware_ttft_ns for b in branches),
        "static comparison expects matching nominal and aware TTFT forecasts",
    )
    maximum = max(max(b.nominal_ttft_ns, b.actual_ttft_ns) for b in branches)
    steps = (maximum + step - 1) // step
    limit = steps * step
    left, right = 232, 684
    height = 126 + (len(branches) - 1) * 52 + 120
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 {height}" role="img" '
        f'aria-label="{escape(title)}" font-family="\'Go\', \'Segoe UI\', system-ui, -apple-system, \'Liberation Sans\', sans-serif" font-size="14" fill="#161812">',
        f"<title>{escape(title)}</title>",
        '<rect width="1000" height="' + str(height) + '" fill="#fff"/>',
        '<path d="M0 2h1000" stroke="#161812" stroke-width="4"/><path d="M0 2h104" stroke="#d2f344" stroke-width="4"/>',
        f'<text x="20" y="34" font-size="22" font-weight="700">{escape(title)}</text>',
        '<text x="20" y="58" fill="#4a5245">TTFT (ms): Solid olive bars show observed forced replay. Hollow blue diamonds mark the serial forecast (nominal and aware agree).</text>',
        '<text x="706" y="92" font-weight="700" fill="#292e25">Observed / forecast (ms) · new MiB</text>',
    ]
    axis_y = 124 + (len(branches) - 1) * 52 + 26
    if is_trace and limit >= TTFT_TARGET_NS:
        target_x = left + TTFT_TARGET_NS * (right - left) / limit
        parts.append(f'<line x1="{target_x:.2f}" y1="98" x2="{target_x:.2f}" y2="{axis_y}" stroke="#a23c13" stroke-width="1.5" stroke-dasharray="4 3"/>')
        parts.append(f'<text x="{target_x + 4:.2f}" y="92" fill="#a23c13" font-size="12" font-weight="700">1,000 ms TTFT target</text>')
    for i, b in enumerate(branches):
        y = 124 + i * 52
        obs_w = b.actual_ttft_ns * (right - left) / limit
        pred_x = left + b.nominal_ttft_ns * (right - left) / limit
        parts.append(f'<path d="M20 {y + 21}H980" stroke="#dce0d5"/>')
        parts.append(f'<text x="20" y="{y + 5}" font-weight="500">{escape(b.label)}</text>')
        parts.append(f'<rect x="{left}" y="{y - 9}" width="{obs_w:.2f}" height="18" fill="#436014"/>')
        parts.append(f'<path d="M{pred_x:.2f} {y - 8}l8 8-8 8-8-8Z" fill="#ffffff" stroke="#125c83" stroke-width="2.2"/>')
        parts.append(
            f'<text x="706" y="{y + 5}" font-variant-numeric="tabular-nums">'
            f"{ms_str(b.actual_ttft_ns)} / {ms_str(b.nominal_ttft_ns)} · {b.new_bytes // MIB}</text>"
        )
    parts.append(f'<path d="M{left} {axis_y}H{right}" stroke="#4a5245"/>')
    for i in range(steps + 1):
        x = left + (right - left) * i / steps
        val = limit * i / steps / MS
        parts.append(f'<path d="M{x:.2f} {axis_y}v5" stroke="#4a5245"/>')
        parts.append(f'<text x="{x:.2f}" y="{axis_y + 20}" text-anchor="middle" fill="#4a5245">{val:,.0f}</text>')
    fastest = " / ".join(f"{b.worker}/{b.cut}" for b in branches if b.actual_ttft_ns == min(observed))
    parts.append(f'<text x="20" y="{axis_y + 48}" font-weight="700">Fastest measured: {escape(fastest)}.</text>')
    if is_trace:
        ref = next(b for b in branches if b.reference)
        note = (
            f"Post-selected case under nominal continuation. Reference cohort: "
            f"{ref.cohort_on_time}/{ref.cohort_offered} on time (all four branches miss the 1,000 ms TTFT target)."
        )
    else:
        note = "Only B cuts are measured while A has 119 ms left. The endpoints B/0 and B/4 tie at 90 ms."
    parts.append(f'<text x="20" y="{axis_y + 72}" fill="#4a5245">{escape(note)}</text>')
    parts.append("</svg>")
    return "".join(parts)


def render_csv_exports(branches: list[Branch], source_fp: str, data_fp: str) -> tuple[str, str]:
    summaries = []
    events = []
    for b in branches:
        row = asdict(b)
        row.pop("events")
        row["gained_ids"] = " ".join(map(str, b.gained_ids))
        row["lost_ids"] = " ".join(map(str, b.lost_ids))
        summaries.append({"revision": source_fp, "data_digest": data_fp, **row})
        events.extend(
            {
                "revision": source_fp,
                "data_digest": data_fp,
                "config": b.config,
                "config_sha256": b.config_sha256,
                "case": b.case,
                "focal_id": b.request_id,
                "branch_worker": b.worker,
                "cut": b.cut,
                "arrival_ns": b.arrival_ns,
                **asdict(event),
            }
            for event in b.events
        )
    return csv_text(summaries), csv_text(events)


def render_static_fallback_html(payload: dict[str, object], hand_svg: str, trace_svg: str) -> str:
    """Rich static HTML fallback embedded inside index.html when JavaScript is disabled or boot fails."""
    ov = payload["overlap_source"]["rollup"]
    prim = ov["primary_slice"]
    grid = ov["grid"]
    tm_cal = {
        (r["trace"], r["model"]): r for r in payload["trace_matrix"]["calibration"]
    }
    return f"""
  <div class="fallback-banner" id="fallback-banner" role="alert">
    <strong>Static fallback view:</strong> Interactive controls require JavaScript. Below are the verified static summary charts and reconciled results embedded directly in this file.
  </div>
  <section class="panel">
    <h2 class="topic-title">Partial-copy hand fixture (Request 3, cuts B/0 to B/4)</h2>
    <div class="badge-row"><span class="badge badge-syn">SYNTHETIC FIXTURE</span><span class="badge">Constructed costs (not A100)</span></div>
    <p>Observed TTFT across forced cuts B/0 to B/4 is 90, 80, <strong>70</strong>, 80, 90 ms (physical copy 0 to 256 MiB). Two blocks fit under worker B's 40 ms remaining phase; a third adds 20 ms of copy wait to save 10 ms of prefill.</p>
    <div class="fallback-svg">{hand_svg}</div>
  </section>
  <section class="panel">
    <h2 class="topic-title">Request 1076 counterfactual branches (Tool/agent, 1x nominal)</h2>
    <div class="badge-row"><span class="badge badge-cf">TRACE COUNTERFACTUAL</span><span class="badge">Post-selected teaching case (1x A100)</span></div>
    <p>Serial forecasts predict 20.77 to 21.57 s, while forced observed TTFT is 1.66 to 4.60 s. All four placements miss the 1,000 ms TTFT target and leave the measured cohort at 133/325 on time (0 gained, 0 lost).</p>
    <div class="fallback-svg">{trace_svg}</div>
  </section>
  <section class="panel">
    <h2 class="topic-title">Mooncake trace findings (separate denominators: Conversation vs Tool/agent)</h2>
    <div class="badge-row"><span class="badge badge-trace">PAIRED TRACE REPLAY</span><span class="badge">Qualified A100 subset</span></div>
    <div class="table-scroll">
      <table class="data-table">
        <thead><tr><th>Study</th><th>Conversation</th><th>Tool/agent</th></tr></thead>
        <tbody>
          <tr><td>Primary aware minus nominal (24 windows)</td><td>0.000 req/s (0/274 contested at 1x)</td><td>0.000 req/s (1/845 contested at 1x)</td></tr>
          <tr><td>Held-out replication (26 blocks, 1,560 s, continuous)</td><td>1,386 / 2,920 on time (98 overlaps, 0 flips)</td><td>1,799 / 8,238 on time (87 overlaps, 0 flips)</td></tr>
          <tr><td>Continuous matrix: budgeted minus longest (sched-aware / aware)</td><td>+1 net (+0.00064 req/s), -2.375 GiB cohort receipts</td><td>+8 net (+0.00513 req/s), -6.188 GiB cohort receipts</td></tr>
          <tr><td>Same-action TTFT median abs error (serial to scheduler-aware)</td><td>{tm_cal[('conversation', 'serial')]['median_abs_error_ms']:.1f} ms to {tm_cal[('conversation', 'scheduler')]['median_abs_error_ms']:.1f} ms</td><td>{tm_cal[('toolagent', 'serial')]['median_abs_error_ms']:.1f} ms to {tm_cal[('toolagent', 'scheduler')]['median_abs_error_ms']:.1f} ms (35 absent)</td></tr>
        </tbody>
      </table>
    </div>
  </section>
  <section class="panel">
    <h2 class="topic-title">Source-queue overlap crossover (54 cells)</h2>
    <div class="badge-row"><span class="badge badge-grid">DESIGNED A100 GRID</span><span class="badge">Not trace prevalence</span></div>
    <p>Elevated <code>some</code> primary slice ({prim['cells']} cells): {prim['wins']}/{prim['cells']} interior wins, mean focal TTFT {prim['mean_ttft_change_ms']:+.3f} ms, mean drain traffic {prim['mean_drain_change_mib']:+.3f} MiB/cell, on-time {prim['on_time']}/{prim['offered']} ({prim['goodput_rps']:.3f} req/s each). Full 54-cell grid: {grid['wins']}/54 wins, mean focal TTFT {grid['mean_ttft_change_ms']:+.3f} ms, total drain saved {-grid['drain_change_mib']:,} MiB, on-time {grid['on_time']}/{grid['offered']} ({grid['goodput_rps']:.3f} req/s each).</p>
  </section>
""".strip()


# ---------------------------------------------------------------------------
# Artifact collection (cache mode & isolated live mode)
# ---------------------------------------------------------------------------

def collect_from_cache(cache_dir: Path) -> dict[str, object]:
    require(cache_dir.is_dir(), f"cache directory not found: {cache_dir}")
    paper_dir = cache_dir / "paper"
    require((paper_dir / "COMPLETE").is_file(), f"cache paper directory incomplete: {paper_dir}")

    def read_text(name: str) -> str:
        p = cache_dir / name
        require(p.is_file(), f"missing cached artifact: {p}")
        return p.read_bytes().decode("utf-8")

    return {
        "paper_dir": paper_dir,
        "hand_measured": read_text("hand-measured.csv"),
        "hand_scores": read_text("hand-scores.csv"),
        "inspect_1076": read_text("inspect-1076.json"),
        "replication": read_text("replication.json"),
        "trace_matrix": read_text("trace-matrix.json"),
        "designed": read_text("designed.json"),
        "placement_regret": read_text("placement-regret.json"),
        "overlap_forced": read_text("overlap-forced.json"),
        "overlap_source_forced": read_text("overlap-source-forced.json"),
        "overlap_source_paired": read_text("overlap-source-paired.json"),
    }


def collect_live(paper_dir: Path | None, scratch_ctx: tempfile.TemporaryDirectory[str], root: Path = ROOT) -> dict[str, object]:
    cargo = ("cargo", "run", "--quiet", "--release", "--locked")
    resolved_paper: Path
    if paper_dir is not None:
        require((paper_dir / "COMPLETE").is_file(), f"paper_dir missing COMPLETE marker: {paper_dir}")
        resolved_paper = paper_dir
    else:
        # Build isolated scratch workspace so reproduce NEVER touches target/paper/
        scratch = Path(scratch_ctx.name)
        exp_dir = scratch / "experiments"
        exp_dir.mkdir()
        (scratch / "data").symlink_to(root / "data")
        (scratch / "profiles").symlink_to(root / "profiles")
        (exp_dir / "paper.toml").symlink_to(root / PAPER_CONFIG)
        run_command(*cargo, "--", "reproduce", "--config", str(exp_dir / "paper.toml"), cwd=root)
        resolved_paper = scratch / "target" / "paper"
        require((resolved_paper / "COMPLETE").is_file(), "isolated reproduce did not produce COMPLETE marker")

    return {
        "paper_dir": resolved_paper,
        "hand_measured": run_command(*cargo, "--", "prefix-oracle", "--with-neighbor", cwd=root),
        "hand_scores": run_command(*cargo, "--", "prefix-oracle", "--scores", cwd=root),
        "inspect_1076": run_command(*cargo, "--", *INSPECT_ARGS, cwd=root),
        "replication": run_command(*cargo, "--", "run-followup", "--config", FOLLOWUP_CONFIG, cwd=root),
        "trace_matrix": run_command(*cargo, "--", "run-trace-matrix", "--config", FOLLOWUP_CONFIG, cwd=root),
        "designed": run_command(*cargo, "--", "run-designed", "--config", FOLLOWUP_CONFIG, cwd=root),
        "placement_regret": run_command(*cargo, "--", "run-placement-regret", "--config", FOLLOWUP_CONFIG, cwd=root),
        "overlap_forced": run_command(
            *cargo, "--example", "check_overlap", "--", "--forced", cwd=root
        ),
        "overlap_source_forced": run_command(
            *cargo, "--example", "check_overlap", "--", "--source-forced", cwd=root
        ),
        "overlap_source_paired": run_command(
            *cargo, "--example", "check_overlap", "--", "--source-paired", cwd=root
        ),
    }


# ---------------------------------------------------------------------------
# Payload assembly and bundle rendering
# ---------------------------------------------------------------------------

def assemble_bundle(raw: dict[str, object], root: Path = ROOT) -> dict[str, str]:
    provenance_inputs = verify_pinned_inputs(root)
    simulator_fingerprint = compute_simulator_fingerprint(root)
    source_fingerprint = compute_source_fingerprint(root)
    paper_cfg = tomllib.loads((root / PAPER_CONFIG).read_text(encoding="utf-8"))

    arrivals_by_trace, qualification = load_trace_sources(root)
    h_branches, hand_a_wait = hand_branches(raw["hand_measured"], raw["hand_scores"])
    t_branches, trace_in_longest = trace_branches(raw["inspect_1076"])
    all_branches = h_branches + t_branches

    primary_data, consumed_digests = parse_primary(raw["paper_dir"], paper_cfg, arrivals_by_trace)
    primary_data["qualification"] = qualification

    # Record deterministic digests of all consumed JSON/CSV command outputs
    for logical_name, raw_key in CACHE_ARTIFACT_SPECS:
        consumed_digests[logical_name] = sha256_bytes(str(raw[raw_key]).encode("utf-8"))

    def serialize_branch(b: Branch, in_longest: bool | None = None) -> dict[str, object]:
        d = asdict(b)
        d["key"] = b.key
        d["in_longest_menu"] = in_longest
        return d

    evidence = {
        "mooncake_pair": parse_mooncake_pair(root),
        "a100_sensitivity": compute_a100_sensitivity(root, paper_cfg),
        "primary": primary_data,
        "hand": {
            "worker_a_wait": hand_a_wait,
            "branches": [serialize_branch(b) for b in h_branches],
        },
        "trace_1076": {
            "branches": [serialize_branch(b, in_l) for b, in_l in zip(t_branches, trace_in_longest, strict=True)],
        },
        "replication": parse_replication(raw["replication"], arrivals_by_trace),
        "trace_matrix": parse_trace_matrix(raw["trace_matrix"], arrivals_by_trace),
        "scoring": scoring_benchmark_snapshot(),
        "placement_regret": parse_placement_regret(raw["placement_regret"], arrivals_by_trace),
        "overlap_source": parse_overlap_source(
            raw["overlap_source_forced"],
            raw["overlap_source_paired"],
            raw["overlap_forced"],
            root=root,
        ),
        "designed": parse_designed(raw["designed"]),
    }

    data_fingerprint = compute_data_fingerprint(evidence, consumed_digests)

    hand_svg = render_comparison_svg(h_branches)
    trace_svg = render_comparison_svg(t_branches)
    branches_csv, timeline_csv = render_csv_exports(all_branches, source_fingerprint, data_fingerprint)

    payload = {
        "provenance": {
            "simulator_fingerprint": simulator_fingerprint,
            "source_fingerprint": source_fingerprint,
            "data_fingerprint": data_fingerprint,
            "build_fingerprint": source_fingerprint,
            "consumed_artifact_count": len(consumed_digests),
            "pinned_inputs": provenance_inputs,
        },
        **evidence,
        "exports": {
            "branches_csv": branches_csv,
            "timeline_csv": timeline_csv,
            "hand_svg": hand_svg,
            "trace_svg": trace_svg,
        },
    }

    fallback_html = render_static_fallback_html(payload, hand_svg, trace_svg)
    json_blob = json.dumps(payload, separators=(",", ":"), ensure_ascii=False).replace("</", "<\\/")

    template = (root / "demo/template.html").read_text(encoding="utf-8")
    font_licenses = "\n\n===========================================================\n\n".join(
        (root / lic).read_text(encoding="utf-8").strip()
        for lic in (FONT_LICENSE, BODY_FONT_LICENSE, MONO_FONT_LICENSE)
    )
    html = (
        template.replace("@@SOURCE_FINGERPRINT@@", escape(source_fingerprint))
        .replace("@@DATA_FINGERPRINT@@", escape(data_fingerprint))
        .replace("@@BUILD_FINGERPRINT@@", escape(source_fingerprint))
        .replace("@@STATIC_FALLBACK@@", fallback_html)
        .replace("@@DISPLAY_FONT@@", base64.b64encode((root / DISPLAY_FONT).read_bytes()).decode("ascii"))
        .replace("@@BODY_FONT_400@@", base64.b64encode((root / BODY_FONT_400).read_bytes()).decode("ascii"))
        .replace("@@BODY_FONT_500@@", base64.b64encode((root / BODY_FONT_500).read_bytes()).decode("ascii"))
        .replace("@@BODY_FONT_700@@", base64.b64encode((root / BODY_FONT_700).read_bytes()).decode("ascii"))
        .replace("@@MONO_FONT_400@@", base64.b64encode((root / MONO_FONT_400).read_bytes()).decode("ascii"))
        .replace("@@MONO_FONT_700@@", base64.b64encode((root / MONO_FONT_700).read_bytes()).decode("ascii"))
        .replace("@@FONT_LICENSE@@", font_licenses)
        .replace("@@DEMO_JSON@@", json_blob)
    )
    require("@@" not in html, "unreplaced template marker in demo/template.html")

    files = {
        "index.html": html,
        "hand.svg": hand_svg,
        "trace.svg": trace_svg,
        "branches.csv": branches_csv,
        "timeline.csv": timeline_csv,
        "hand-measured.csv": raw["hand_measured"],
        "hand-scores.csv": raw["hand_scores"],
        "inspect-1076.json": raw["inspect_1076"],
    }
    for name, content in files.items():
        if name not in ("inspect-1076.json", "hand-measured.csv", "hand-scores.csv"):
            assert_no_em_dash(content, name)
    return files


def publish_bundle(output: Path, files: dict[str, str]) -> None:
    if output.exists() or output.is_symlink():
        raise ValueError(f"output already exists: {output} (choose a fresh directory)")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".demo-") as temp:
        staged = Path(temp) / "bundle"
        staged.mkdir()
        for name, content in files.items():
            (staged / name).write_text(content, encoding="utf-8", newline="\n")
        if output.exists() or output.is_symlink():
            raise ValueError(f"output already exists: {output}")
        staged.rename(output)


def save_cache_bundle(cache_dir: Path, raw: dict[str, object]) -> None:
    """Atomically populate a fresh verified audit cache directory from live simulator outputs."""
    if cache_dir.exists() or cache_dir.is_symlink():
        raise ValueError(f"cache destination already exists: {cache_dir} (choose a fresh directory)")
    cache_dir.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache_dir.parent, prefix=".audit-cache-") as temp:
        staged = Path(temp) / "cache"
        staged.mkdir()
        shutil.copytree(Path(raw["paper_dir"]), staged / "paper", symlinks=False)
        for logical_name, raw_key in CACHE_ARTIFACT_SPECS:
            (staged / logical_name).write_bytes(str(raw[raw_key]).encode("utf-8"))
        if cache_dir.exists() or cache_dir.is_symlink():
            raise ValueError(f"cache destination already exists: {cache_dir}")
        staged.rename(cache_dir)


def publish_showcase(html: str, target: Path = SHOWCASE_PATH) -> None:
    assert_no_em_dash(html, str(target))
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=target.parent, prefix=".index-", suffix=".html")
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as f:
            f.write(html)
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, target)
    except Exception:
        if tmp_path.exists():
            tmp_path.unlink()
        raise


def build(
    output: Path | None = None,
    *,
    from_cache: Path | None = None,
    paper_dir: Path | None = None,
    save_cache: Path | None = None,
    publish_showcase_flag: bool = False,
    root: Path = ROOT,
    showcase_target: Path = SHOWCASE_PATH,
) -> dict[str, str]:
    require(
        output is not None or publish_showcase_flag or save_cache is not None,
        "specify an output directory, --publish-showcase, --save-cache, or a combination",
    )
    if from_cache is not None and paper_dir is not None:
        raise ValueError("cannot combine --from-cache with --paper-dir")
    if from_cache is not None and save_cache is not None:
        raise ValueError("cannot combine --save-cache with --from-cache")
    if output is not None and (output.exists() or output.is_symlink()):
        raise ValueError(f"output already exists: {output} (choose a fresh directory)")
    if save_cache is not None and (save_cache.exists() or save_cache.is_symlink()):
        raise ValueError(f"cache destination already exists: {save_cache} (choose a fresh directory)")
    if output is not None and save_cache is not None:
        out_res = output.resolve()
        cache_res = save_cache.resolve()
        require(
            out_res != cache_res and out_res not in cache_res.parents and cache_res not in out_res.parents,
            f"output ({output}) and --save-cache ({save_cache}) must be distinct non-overlapping paths",
        )

    verify_pinned_inputs(root)
    paper_cfg = tomllib.loads((root / PAPER_CONFIG).read_text(encoding="utf-8"))

    # Layer 2 cryptographic manifest verification for reuse modes before invoking live commands or parsing
    if from_cache is not None:
        verify_simulator_fingerprint_for_reuse(root, "--from-cache")
    if paper_dir is not None:
        verify_simulator_fingerprint_for_reuse(root, "--paper-dir")
        verify_paper_dir_digest(paper_dir, paper_cfg, "--paper-dir")

    with tempfile.TemporaryDirectory(prefix="kv-crossover-demo-scratch-") as scratch_dir:
        if from_cache is not None:
            raw = collect_from_cache(from_cache)
            verify_cached_artifacts(raw, paper_cfg)
        else:
            raw = collect_live(paper_dir, _DirHandle(scratch_dir), root=root)
        files = assemble_bundle(raw, root=root)
        if save_cache is not None:
            save_cache_bundle(save_cache, raw)

    if output is not None:
        publish_bundle(output, files)
    if publish_showcase_flag:
        publish_showcase(files["index.html"], target=showcase_target)
    return files


class _DirHandle:
    """Thin wrapper giving collect_live a .name attribute matching TemporaryDirectory."""

    def __init__(self, name: str) -> None:
        self.name = name


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", nargs="?", type=Path, help="fresh destination bundle directory")
    parser.add_argument(
        "--from-cache",
        type=Path,
        default=None,
        help="build from a verified audit cache directory (e.g. target/audit-cache)",
    )
    parser.add_argument(
        "--paper-dir",
        type=Path,
        default=None,
        help="reuse an already-verified complete primary output directory instead of running reproduce",
    )
    parser.add_argument(
        "--save-cache",
        type=Path,
        default=None,
        help="atomically save verified live simulator outputs into a fresh audit cache directory (e.g. target/audit-cache)",
    )
    parser.add_argument(
        "--publish-showcase",
        action="store_true",
        help="atomically write the standalone showcase to demo/index.html",
    )
    args = parser.parse_args(argv)
    try:
        files = build(
            args.output,
            from_cache=args.from_cache,
            paper_dir=args.paper_dir,
            save_cache=args.save_cache,
            publish_showcase_flag=args.publish_showcase,
        )
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
        sys.exit(f"demo build failed: {exc}")

    if args.save_cache is not None:
        print(f"Saved verified audit cache to {args.save_cache}")
    if args.output is not None:
        print(f"Published interactive demo bundle to {args.output / 'index.html'} ({len(files['index.html'].encode('utf-8')):,} bytes)")
    if args.publish_showcase:
        print(f"Published standalone showcase to {SHOWCASE_PATH} ({len(files['index.html'].encode('utf-8')):,} bytes)")


if __name__ == "__main__":
    main()
