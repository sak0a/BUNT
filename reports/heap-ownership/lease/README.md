# Private ownership for one masked draw

This experiment implements the unsafe `Lease` and `NativeLease` contracts in BUNT #67 at `412e3007ae58d1cb4707d2417d8fff97eaa9ba70`. It uses a fresh, single-node D3D12 device context supplied by a future Windows test. No executable, device or title content is required for the Linux checks. No change to a shipped draw path.

## Reproduce

From the repository root, set `kit` to this directory. Use Linux, Rust 1.98.1 with the Windows MSVC target and cached dependencies for `windows` 0.62.2, Git, cc, Python 3.10+ and DXC/DXV. Use a fresh path outside the repository. If the V2 prefix fixture has already run, its output directory can be reused.

```sh
kit="$PWD/reports/heap-ownership/lease"
out=$(mktemp -d)
python3 -B reports/city-bindings/prefix_emit/run.py "$PWD" "$out/prefix"
python3 -B "$kit/check.py" "$PWD" "$out/prefix"
```

The runner applies the V2 patch to a scratch copy of the #67 host, pins the SHA-256 and exact V2 sidecar for `amd/paired/w64-masked-0.dxil`, and embeds that one shader. The runner also pins the serialized root layout and vertex shader. DXV accepted both stages. DXC verified the root signature against each stage and rejected a second signature with the wrong table register. Seven portable Rust tests passed. The Windows-target Rust check passed. A separate intentionally failing consumer proved that neither a foreign ID3D12Resource nor private adapter access type-checks. The portable tests exercise the actual scene packing, writer and fence bank using mock lifetime sentinels. They do not execute the native queue, command list or graphics pipeline.

## Ownership and restrictions

- `Trial::take` needs a dedicated debug device whose info queue no other caller clears, filters or mutates. The adapter can be taken once per process. The private generation uses one direct queue, allocator and list. No bundle, indirect argument, async queue, shared handle, live guest pointer or external recording callback is accepted. Require shader model 6.6 and resource binding tier 3.
- `submit_raw` moves exactly 1,024 CPU slots and four root words. A slot is null or an immutable raw-buffer view with 1–512 words, four-byte-aligned stride in 4–65,536, and a shift of 0, 4, 8 or 12 bytes. The exact shader selects `b0[1] & 1023`. Refuse an overflow or out-of-range fetch for the selected slot. The CPU caller must have obtained **the right** coherent inputs. Moving a stale or fabricated snapshot cannot establish its provenance. This module never borrows a mutable title heap.
- The owner creates a new 1,025-entry shader-visible heap, reconstructs all null or raw views in slots 0–1023 and reserves only 1024 for the typed table at t1 space8. The PSO is built from the pinned pixel shader, a fullscreen vertex shader and a compiled signature. Both original metadata arrays, all reachable payloads and the paired buffer come from the same sealed scene. The direct list binds this heap before the signature and executes one 128×128 offscreen draw. No UI, present or device capture.
- The bank installs ownership before the first potentially submitted operation. It retains the heap, backing buffers, target, RTV heap, command allocator, signature, PSO, queue, list and unique fence until exact positive completion. Pending work refuses another experiment. A preparation rejection leaves a separate original route available on a healthy device. After a possible submit there is no fallback replay. A panic after installation, signal failure, device loss, unexpected completion or changed diagnostic counters at completion permanently stop recovery of that generation. Early abandonment intentionally leaves any unresolved owner pinned. A dedicated process bounds that retention to one generation.
- The debug counters are checked before accepting the descriptors and again **after** reading the fence before dropping resources. This is conservative and may reject benign diagnostics. It does not replace debug-layer and image checks on hardware.

## Cost and decision

This is a correctness reference. It requests a whole private legacy arena with two 8 MiB metadata arrays and up to 2 MiB of payload, plus an 8 KiB table, 8 KiB transient V2 staging and a 256 KiB logical float target. The experiment checks reported committed resource sizes and V2 staging against the supplied budget. The budget excludes CPU source data and scratch, descriptor heaps, PSO and driver bookkeeping. It cannot predict residency or peak device usage.

**Hold runtime adoption.** A new heap, arena, descriptor population, queue and PSO per draw are expensive. This proves an isolated ownership boundary for one shader only. It does not prove a direct link to arbitrary live draw inputs, a safe shared generation, or a time saving. Before broader use, run debug-layer validation, compare rendered output with the original at sector boundaries, test pending/error paths and measure CPU, memory, fence and GPU costs including setup and fallback. Roll back by discarding the private test and retaining the baseline and its own cache.
