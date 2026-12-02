# A100 Service-Time Profile: Cost of One Worker Phase

> **Summary (Model Predictions, Not End-to-End GPU Measurements):**
> - [`a100.csv`](a100.csv) is a lookup table of **Vidur predicted durations** (in nanoseconds) for single transformer compute phases of original Llama 3 8B on **one A100** (`TP = PP = 1`), **not** end-to-end serving latency measurements.
> - Upstream profiling inputs come from [Vidur's published A100 MLP and attention profiles](https://github.com/microsoft/vidur/tree/abae7f63aa857300f5cdc6f5e0d27860cd24721b/data/profiling/compute/a100/meta-llama/Meta-Llama-3-8B) pinned at commit `abae7f63aa857300f5cdc6f5e0d27860cd24721b`.
> - For coverage boundaries, H200 comparison, and the simulator's lookup charging rules, see [hardware qualification](qualification.md).

---

## What the Predictor Models (and Excludes)

Vidur fits per-operation random-forest models to median kernel timings and sums transformer block costs across all **32 layers**. [`export_a100.py`](export_a100.py) queries `get_execution_time` on single-phase batches and rounds the predicted seconds to the nearest nanosecond.

- **Included:** Single-phase transformer layer compute (attention and MLP work) across 32 layers for Llama 3 8B on one A100 (`TP = PP = 1`).
- **Excluded:** CPU scheduling and sampling overhead, token embedding and final softmax, queueing delays, and KV-cache network transfers.
- **Block-size distinction:** Vidur's internal 16-token attention kernel block is unrelated to the Mooncake trace's 512-token unit of prefix reuse.

---

## Exported Lookup Domain (`a100.csv`)

Each row in [`a100.csv`](a100.csv) uses the schema `phase,batch_size,cached_bucket_tokens,new_tokens_per_request,predicted_ns`:

| Phase | Batch and new tokens | Cached-context key (tokens already processed) |
| --- | --- | --- |
| **Prefill** | 1 request, exact chunk of `1` to `128` new tokens | Round processed context **up** to a multiple of `64` (`0` stays `0`); exported only when `cached_bucket_tokens + new_tokens_per_request <= 8,192`. |
| **Decode** | `1` to `8` requests, `1` token each | Take the integer floor of the mean processed tokens across the batch, then round **up** to a multiple of `64`; buckets span `64` to `8,192`. |

### Interpretation and Coverage Caveats

- **Whole-batch duration:** `predicted_ns` is the elapsed time for the **entire batch**, not a per-request duration.
- **Mean-context collapsing:** Under Vidur's decode bucketing, an unequal pair of active contexts (`512` and `1,536` tokens) maps to the exact same key (`1,024`) and prediction as two equal `1,024`-token contexts. This discards context skew; it is a property of Vidur's mean feature, not evidence that arbitrary skewed mixes execute at the same speed.
- **Hard domain boundaries:** Respect individual model context limits (`8,192` tokens). Missing keys have no value in the table (no extrapolation or clamping to boundary rows).
- **Predictor domain vs. measurement coverage:** Exporting a grid row does not prove direct hardware profiling at that exact point (for example, Vidur's released A100 attention prefill samples start at `32` new tokens). [Hardware qualification](qualification.md) audits upstream sample coverage and defines how the simulator charges short prefill tails and decode batches within sampled ranges.

---

## Random-Forest Predictor Settings

To keep CPU-only regeneration fast and deterministic, [`export_a100.py`](export_a100.py) trains Vidur's random forest from scratch in a temporary cache using one fixed hyperparameter configuration rather than Vidur's full tuning grid:

| Setting | Value |
| --- | --- |
| Trees (`num_estimators`) | `32` |
| Max depth (`max_depth`) | `16` |
| Minimum split (`min_samples_split`) | `2` |
| Cross-validation folds (`k_fold_cv_splits`) | `2` |
| Training threads (`num_training_job_threads`) | `1` (serial fits) |
| NumPy seed | `42` |

---

## Regenerate and Verify (CPU Only)

From the repository root with Git, `uv`, and CPython 3.12 (tested on Linux x86-64 with CPython 3.12.3):

```sh
work=$(mktemp -d)
git clone https://github.com/microsoft/vidur "$work/vidur"
git -C "$work/vidur" checkout --detach abae7f63aa857300f5cdc6f5e0d27860cd24721b
uv venv --python 3.12 "$work/env"
uv pip install --python "$work/env/bin/python" -r profiles/requirements.txt
"$work/env/bin/python" profiles/export_a100.py "$work/vidur" "$work/a100.csv"
cmp profiles/a100.csv "$work/a100.csv"
"$work/env/bin/python" -B profiles/check_a100.py "$work/vidur"
```

After cloning and installing dependencies from [`requirements.txt`](requirements.txt), the exporter requires neither network access nor Llama model weights. Source file and output table SHA-256 digests are recorded in [`../experiments/paper.toml`](../experiments/paper.toml).

### Consistency Verification (`check_a100.py`)

[`check_a100.py`](check_a100.py) compares two shipped rows against fresh calls to the pinned predictor:

| Checked phase | Batch shape | Shipped `a100.csv` value | Tolerance vs. unrounded prediction |
| --- | --- | ---: | --- |
| Prefill | 1 request, `128`-token chunk after `6,144` processed tokens | **18,696,410 ns** | Within `0.5 ns` |
| Decode | 2 requests, unequal contexts `512` and `1,536` (mean `1,024`), 1 token each | **10,884,036 ns** | Within `0.5 ns` |

These checks verify exporter and predictor consistency only; they are **not** hardware GPU validation or routing outcomes.
