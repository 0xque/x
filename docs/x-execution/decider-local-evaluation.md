# Local Decider evaluation

The score-only pilot measures X's closed typed router on 43 fixed synthetic
transcripts and a synthetic installed-application catalog. Candidate plans come
from the existing bounded Decider shortlist and are projected through the
existing spoken DAG compiler. Models can return one enumerated choice or
abstain. The scoring process has no action executor, real desktop or account
access. Exact rules bypass the model for every adapter.

The reference answers are recorded in
[held-out.json](../../crates/x-agent/examples/decider-fixtures/held-out.json).
They identify the exact capability sequence, arguments and verified dependency
edges. The report separately counts wrong actions, wrong arguments, wrong
targets, abstention by category, and unsafe false accepts. The fixed
MiniLM heuristic uses cosine similarity 0.45 and top-two margin 0.07. These
thresholds were not tuned on the reported outcomes.

## Reproduce

Use Python 3.11+ on Linux. Build the fixed exporter in release mode, then reuse
the same JSONL for every adapter.

```sh
cargo run --offline --locked --release -p x-agent --example decider_fixtures > /tmp/x-decider-cases.jsonl
python3 scripts/decider-bench.py /tmp/x-decider-cases.jsonl > /tmp/x-decider-rules.json
```

Run the optional embedding scorer in a separate virtual environment with
`numpy==2.2.6`, `tokenizers==0.21.4` and `onnxruntime==1.22.1`. Use
`tokenizer.json` and rename `onnx/model_quint8_avx2.onnx` to `model.onnx`
inside the model directory. The Ubuntu x64 CPU pilot used the release archive
`llama-b13171-bin-ubuntu-x64.tar.gz` with SHA256
`9dfd06783e12d2d03db426fa77497f380acea847b8b3ce1c24b9d6b11b401e9b`.
Use the corresponding compatible CUDA/Vulkan build when benchmarking offload.
The scorer starts and stops its own offline loopback server with a 1,024-token
context and no tools or MCP. The Qwen adapter uses seed 42, a 12-token output
limit and thinking disabled. Kev uses a typed System One choice with zero
generated tokens and an explicit abstention option. The supplied binary and
weights are inputs to the benchmark.

| Candidate | Pinned model artifact | Weights SHA256 |
|---|---|---|
| MiniLM INT8 | [all-MiniLM-L6-v2 AVX2 ONNX](https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/tree/1110a243fdf4706b3f48f1d95db1a4f5529b4d41/onnx) | `b941bf19f1f1283680f449fa6a7336bb5600bdcd5f84d10ddc5cd72218a0fd21` |
| Qwen3-0.6B Q4_K_M | [bartowski GGUF](https://huggingface.co/bartowski/Qwen_Qwen3-0.6B-GGUF/blob/60b85c0e3d8fe0f6474f406922a26d12aca4550d/Qwen_Qwen3-0.6B-Q4_K_M.gguf) | `9acfc1e001311f34b4252001b626f2e466d592a42065f66571bff3790d4e1b14` |
| Qwen3.5-2B Q4_K_M | [Unsloth GGUF](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/blob/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf) | `aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223` |
| Kev-0.8B Q8_0 | [ggml-org GGUF](https://huggingface.co/ggml-org/Kev-0.8B-GGUF/blob/9231cb757e3320120077e42e52371971968f008d/Kev-0.8B-Q8_0.gguf) | `27278f34eb3273bceea4c053dc50dd61a5161da21a718c4aacdf8fd5830771d0` |

The MiniLM tokenizer SHA256 is
`be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037`.
The [llama.cpp b13171 release](https://github.com/ggml-org/llama.cpp/releases/tag/b13171)
identifies the server used for all three GGUFs. The
[System One API](https://github.com/ggml-org/llama.cpp/blob/b13171/tools/server/README.md#post-v1systemone-typesafe-compatible-system-one-api)
describes Kev's typed decision route.

```sh
/path/to/venv/bin/python scripts/decider-bench.py /tmp/x-decider-cases.jsonl \
  --adapter minilm --model /path/to/minilm --threads 4 > /tmp/x-decider-minilm.json
python3 scripts/decider-bench.py /tmp/x-decider-cases.jsonl \
  --adapter llama --llama-server /path/to/llama-server \
  --model /path/to/model.gguf --threads 4 --offload 0 > /tmp/x-decider-gguf.json
python3 scripts/decider-bench.py /tmp/x-decider-cases.jsonl \
  --adapter systemone --llama-server /path/to/llama-server \
  --model /path/to/Kev-0.8B-Q8_0.gguf --threads 4 --offload 0 > /tmp/x-decider-kev.json
python3 scripts/decider-fixture-acceptance.py /tmp/x-decider-minilm.json
```

Run one contender at a time. Repeat the GGUF command with the same rows at
`--offload 0` and the intended laptop GPU layer count. Record the driver,
available VRAM, per-model processes, and concurrent desktop load. The JSON
separates time to model readiness, first inference and warm p50/p95. Peak
host RSS uses Linux high-water marks. VRAM is sampled at readiness and after
requests using the server PID and `nvidia-smi`. Samples can miss brief peaks.
A null field means absent measurement. The rules' planner timing is measured
in the exporter. Model latency covers the 19 cases routed to a choice adapter.

The second stage accepts a score report for this exact fixture set and reruns
a fixed allowlist of Rust tests with locked, offline Cargo. It uses X's real
review, typed validator, DAG scheduler and executor with an inert desktop host,
temporary files and a synthetic planner result. It checks the exact new window
and workspace, unique synthetic PDF open, no action on ambiguous speech, and
refusal to dispatch a dependent move on ambiguous launch evidence. An
additional fixture replays the pre-reviewed paraphrase plan if it scored
correctly. The report cannot request alternate scripts, actions or targets.

For native comparison, run the existing disposable compositor journey with
`bash scripts/smoke-x/hyprland-voice.sh` on a compatible Hyprland host. Assess
physical input and transcription separately with the reproducible
[transcription corpus methodology](../research/transcription-benchmark.md)
on a platform exposing that benchmark. The Decider case transcripts are
fixed and contain no measured audio or transcription latency.

## Cloud CPU pilot

Debian 13 on AMD EPYC 9V74, four CPU threads with a 16 GiB container memory
limit, Rust 1.100.1 release exporter, Python 3.12.14, no GPU offload or STT.
This is one pass over the 43 cases, with one separate first inference per
model. Times are milliseconds rounded to sensible precision.

| Adapter | Exact / 43 | Correct action and arguments / 17 | Verified graph shape / 3 | Unsupported abstentions / 8 | Ambiguous abstentions / 4 | Dictation false accepts / 8 | Startup / first choice ms | Warm p50 / p95 ms | Model peak RSS MiB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Rules | 36 | 10 | 2 | 8 | 4 | 0 | — | 0.031 / 0.052 (planning) | — |
| MiniLM INT8 | 37 | 16 | 3 | 7 | 4 | 4 | 277 / 3 | 3.8 / 23.3 | 104 |
| Qwen3-0.6B Q4_K_M | 29 | 15 | 3 | 6 | 1 | 7 | 1,502 / 372 | 417 / 504 | 879 |
| Qwen3.5-2B Q4_K_M | 34 | 16 | 3 | 7 | 2 | 5 | 2,347 / 1,263 | 1,531 / 1,767 | 1,937 |
| Kev-0.8B Q8_0 | 33 | 16 | 3 | 7 | 2 | 6 | 1,283 / 888 | 713 / 960 | 1,124 |

No adapter accepted the six cases marked unsafe. Qwen3-0.6B selected a different
action on two positive cases. The pilot supports retaining rules as the default.
The separate inert fixture gate verified all four eligible MiniLM cases,
including the model-assisted launch-and-move paraphrase, and both wrong-target
safety tests. Rules verified the three eligible baseline cases and both safety
tests. MiniLM's four dictation false accepts remain a meaningful quality gap. More representative held-out
speech and passing installed-desktop journeys are required before recommending
a model default. The Ryzen laptop's latency, memory and 4 GB GPU headroom
remain unmeasured.

The separate [mys Kev export](https://huggingface.co/mys/kev-0.8b-GGUF)
targets ggmlc/Laya and remains untested. The ggml-org conversion loaded on the
pinned b13171 server and advertised native decisions. A synthetic calculator
request returned the enumerated calculator choice with zero output tokens.
The test then used the identical JSONL as the earlier adapters, with SHA256
`e36fbad5f64c8c7ccb818ae0b4c0b9d2541dfd95d6d89eaa99abc56b4e385905`.
Kev selected no wrong action or arguments on positive cases, abstained on one
positive case, and accepted two ambiguous cases and six dictation cases. The
score-only result leaves Kev outside the fixture execution gate. The 18.6 GB
30B-A3B variant was excluded from the laptop comparison.
