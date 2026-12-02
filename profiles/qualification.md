# Hardware Qualification: Select the A100, Restrict the Workload

> **Summary (Subset-Experiment Scope):**
> - Every routing policy in `kv-crossover` runs on two identical single-A100 workers running original **Llama 3 8B** (`<= 8,192` total tokens per request).
> - **This is a subset experiment, especially for Conversation:** enforcing the 8,192-token limit retains **53.70%** of Conversation requests (`6,461 / 12,031`) but only **14.95%** of its unlimited-history potential reusable prefix tokens (`8,080,384 / 54,063,104`). Tool/agent retains **77.63%** of requests (`18,326 / 23,608`) and **61.78%** of potential reusable prefix tokens (`71,506,432 / 115,741,696`).
> - Qualified replay results apply strictly to this `<= 8,192`-token subset and do **not** estimate goodput for the full Mooncake FAST '25 releases.

![A100 qualification filter retention](../experiments/figures/a100-qualification.svg)

---

## A100 vs. H200 Candidate Comparison

| Per worker | A100 / Llama 3 8B (Selected) | H200 / Llama 3.1 8B (Not Selected) |
| --- | --- | --- |
| **Model context (input + output)** | [8,192](https://github.com/meta-llama/llama3/blob/main/MODEL_CARD.md) | [131,072](https://huggingface.co/meta-llama/Llama-3.1-8B/blob/main/config.json) (both full-trace maxima of `126,527` fit) |
| **Device memory** | [80 GB Vidur SKU](https://github.com/microsoft/vidur/blob/abae7f63aa857300f5cdc6f5e0d27860cd24721b/vidur/config/device_sku_config.py) | [141 GB](https://www.nvidia.com/en-us/data-center/h200/) |
| **Modeled KV budget** | **48 GiB** = `393,216` tokens | **96 GiB** = `786,432` tokens (comparison only) |
| **Service-cost source** | Vidur transformer phase predictor with published attention **and** MLP measurements | Published FlashInfer *attention kernel* times, not a full worker phase |

### KV Memory Budget Derivation

For capacity budgeting, interpret `GB` as decimal (`10^9` bytes):

- Allow **17 GB** for roughly 8 billion two-byte model weights and reserve **8 GB** for runtime and workspace on either GPU.
- Round down further to the modeled KV budgets above (**48 GiB** on A100, **96 GiB** on H200). These are explicit modeling budgets, not direct measurements of free HBM.
- Both Llama 3 8B and Llama 3.1 8B require:
  ```text
  2 (K and V) * 32 layers * 8 KV heads * 128 elements * 2 bytes = 131,072 bytes/token
  ```
- Under these budgets, even the largest single model-supported request fits on one worker, while concurrent requests and retained prefixes compete for one finite cache. Device memory alone cannot extend a model's context limit or supply missing compute timing samples.

---

## Why H200 Was Not Selected for All Arrivals

Public ServingStudio H200 measurements do not provide a complete, validated worker-phase timing model across the Mooncake trace range. Filtering ServingStudio's H200 tables to BF16 queries/KV, 32 query heads, 8 KV heads, and head dimension 128 yields:

- **Prefill coverage ([`flashinfer_attn_prefill.md`](https://servingstudio.cs.washington.edu/kernels/flashinfer_attn_prefill.md)):** Only **270** rows across backends, with minimum append `128` tokens and maximum `prefix + append` of **81,920** tokens. **137** Conversation prompts and **114** Tool/agent prompts exceed `81,920` tokens on prompt length alone.
- **Decode coverage ([`flashinfer_attn_decode.md`](https://servingstudio.cs.washington.edu/kernels/flashinfer_attn_decode.md)):** **486** rows restricted to power-of-two batch sizes from `1` to `256`, assigning equal context `floor(total / batch)` to each request rather than measuring arbitrary skewed context mixes.
- **Kernel-only scope:** Both tables report sparse, cold-cache CUPTI kernel launch timings excluding planning; prefill assumes contiguous KV for a single request. Even multiplying attention timings by 32 layers omits projections, normalization, and feed-forward (MLP) compute (see ServingStudio's [single-GPU Llama-3.1-8B deployment tree](https://servingstudio.cs.washington.edu/models/Llama-3.1-8B/llama3_dense.md)).

A separately validated composite H200 phase profile could revisit this choice.

---

## Selected A100 Lookup Domain and Charging Rules

The simulator loads the single verified table [`a100.csv`](a100.csv) into memory once (never reopening per phase), checking its pinned revision and SHA-256 against [`../experiments/paper.toml`](../experiments/paper.toml). See the [A100 profile guide](README.md) for table schema and CPU-only regeneration checks. All table entries are **predicted nanoseconds**, not end-to-end GPU measurements.

### Prefill Charging

- Prefill advances in **128-token chunks** starting from a **512-token** reuse boundary (or `0`). Only a prompt's final chunk may be shorter than 128 tokens.
- **Explicit tail charging:** New-token counts of **1 to 64** are charged as **64**, and **65 to 128** are charged as **128**, without adding any padding to logical token progress or KV reservations.
- **Sampled coverage:** Both charged shapes (`64` and `128`) at every reachable chunk start (`0, 128, ..., 8064`) occur directly in Vidur's pinned `TP = 1` A100 attention inputs. This explicit approximation avoids treating tiny exported tail predictions as measured shapes, at the cost of potentially overcharging short tails.
- Misaligned chunk starts and out-of-range chunk sizes fail hard rather than falling back.

### Decode Charging

- Decode advances **1 token per request** for batch sizes **1 to 8**, requiring every active request's processed context to lie in **`1` to `8,191`** tokens.
- The simulator computes the integer floor of the batch mean processed context, then rounds **up** to a multiple of `64` (buckets `64` to `8,192`).
- **Sampled ranges:** Vidur's `TP = 1` attention samples span **`32` to `16,128`** cached tokens for each selected batch size, and MLP inputs span **`1` to `32,768`** tokens (covering both charged prefill chunks, though not every small decode batch size).
- **No extrapolation beyond coverage:** Lookups remain strictly inside those sampled ranges (without claiming that every individual key or unequal context mix was directly measured). Mean context hides skew across batch members, and there is no fallback to boundary rows beyond coverage. Sensitivity to modeled compute costs is evaluated separately in [`../experiments/boundary.md`](../experiments/boundary.md).

---

## Fixed Qualified Cohort and Loss of Prefix Reuse

Before any router sees a request, the workload filter keeps only records with positive input and output lengths satisfying:

```text
input_tokens > 0, output_tokens > 0, and input_tokens + output_tokens <= 8,192
```

Filtering runs strictly offline (never as a router backlog estimate) and preserves original file order, one-based line IDs, inter-arrival gaps, and tied timestamps without renumbering or compressing the stream. To reproduce both full and qualified denominators from the repository root, run:

```sh
cargo run --locked -- audit --config experiments/paper.toml
```

| Workload | Requests retained / original | Unlimited-history reusable prefix tokens retained / original |
| --- | ---: | ---: |
| **Conversation** | `6,461 / 12,031` (**53.70%**) | `8,080,384 / 54,063,104` (**14.95%**) |
| **Tool/agent** | `18,326 / 23,608` (**77.63%**) | `71,506,432 / 115,741,696` (**61.78%**) |

### Reusable Token Accounting Definition

For each arrival, count its longest ordered prefix of **full 512-token blocks** shared with any earlier prompt in that stream, then sum across all arrivals. This calculation runs twice from empty history (once on the full trace and once on the qualified subset), so excluded requests act as neither consumers nor donors in the numerator. These figures measure **unlimited-history potential reuse**, not realized finite-cache hits or physical bytes transferred.
