# Can BUNT supply cheaper city shader inputs?

**Keep both experiments offline.** This follow-up to [#66](https://github.com/sak0a/BUNT/pull/66) has a working CPU mesh address path and two pixel metadata capacities. The mesh trial is ready for an offline coverage count. Pixel metadata still needs a reliable owner of the immutable descriptor generation. No production source, game asset, live cache, benchmark setting or Windows executable changes here.

Base `64b4941d913584ec617fcde1d2009a884c8c5450` includes [#64](https://github.com/sak0a/BUNT/pull/64). Use separate fresh copies for the two experiments. The scratch patches overlap in the shader compiler. Do not combine them or mix their caches with a running comparison.

## Follow-up after the city census

The #67 diagnostic admitted no mesh or pixel variants. Reuse the existing private captures before scheduling another drive. These two **separate** offline experiments neither install code into the current renderer nor modify the benchmark.

1. [Replay fourth-row mesh constants](mesh_row/README.md) from the observed x and y source positions. Require proof of spare capacity, compare saved bytes and report the first failing predicate. Four synthetic programs saved one DXIL instruction each. Independent tests covered 273 binding permutations and 16 guest containers.
2. [Inventory pixel resource declarations](pixel_table/README.md) before trying the aligned table specialization. The measured exclusions do not identify the distribution of other layouts. The alternative follows BUNT's list and view-shift code. Without a verified immutable generation and packet-specific reachability, the production decision is to keep the original shader.

The following sections preserve the original V1/V2 study. Its synthetic results do not establish city eligibility or any frame-time gain.

## Decision and evidence

| Priority | Candidate | What the tests establish | Remaining cost and risk |
|---|---|---|---|
| First | [Mesh predecode](mesh/README.md) with the [root writer](mesh_host/README.md) | Two synthetic Wave64 programs now read the exact slot and origin from words 6 and 7 of the same 8-word packet. No new parameter or readback. The original loop supplied zero to both new fields. All 2²⁷ field combinations passed the corrected writer. | Medium implementation complexity. CPU work per eligible bind and cache versioning. Admission requires an unusually specific layout. Reject unsupported paths and count actual matches first. |
| Second | [Bounded pixel shader](prefix_emit/README.md) and [8 KiB host table](prefix_host/README.md) | For a proved 10-bit index, a 1,024-element SRV covers every lookup. Six distinct synthetic PS outputs qualified across two profiles. Each saved six DXIL operations and one metadata read. | High complexity. The 8 KiB upload width and 8 KiB staging payload are each 2,048× smaller than V1. Committed allocation can be larger. A whole immutable generation and the original tables are still necessary. |
| Control | [Full pixel shader](pixel_emit/README.md) and [16 MiB host table](pixel_host/README.md) | The same slot selects stride and shift via one `Buffer<uint2>` read. The AMD null/CBV branch stays intact. A full-domain writer check covered two snapshots of 2,097,152 elements. | High complexity. An additional 16 MiB upload plus transient 16 MiB staging can outweigh the shader work. Reject per-draw rebuilding. Use the original shader for unsupported variants. |

Confidence is high for the exact synthetic outputs and static counts below. It is low for any net gain in live city scenes. Both pixel representations request eight payload bytes per lookup pair. One fewer load does not establish lower traffic or latency.

| Test settings | CPU predecode | Full pixel table | Bounded pixel table |
|---|---:|---:|---:|
| Generic, 16 inputs per column | 2 | 12 | 4 |
| AMD, 16 inputs per column | 2 | 16 | 8 |
| RDNA2 simulation | 2 of 64 expanded mesh cases | 0 of 16 | 0 of 16 |

The mesh and pixel input sets are different. Pixel widths duplicate emitted code. The RDNA2 pixel workaround is deliberately retained. **None of these fractions measure city eligibility.** The 14 earlier candidate reads are a screening list. The [private census](mesh/census/README.md) can test saved guest mesh containers against matching DXIL. Previously translated DXIL alone cannot prove root layout.

[Compiler and raster evidence](drivers/README.md) covers 132 null-device compiler pairs and 1,344 synthetic software draw pairs. For AMD-profile GFX1201, mesh code was zero to three instructions shorter and pixel code was zero to eight shorter. A generic mapping added up to four instructions. Color, depth and stencil agreed at all 22,020,096 tested pixel positions. Actual Windows ISA, image parity, milliseconds, FPS and allocation savings are unmeasured.

## Independent review and rejection tests

- The first mesh version invoked dead-code elimination when disabled. It now requires that optimizer bit. Expanded layout, probe, width, replacement, indirect, cache and malformed packet checks found no remaining offline blocker. Four unchanged diagnostic cases with cleanup disabled still fail DXV on both sides. See [the exception](mesh/README.md).
- The first pixel version missed all AMD-profile fixtures because of a real null/CBV guard. The second version preserves the guard and rejects unknown control flow. A raw payload user must survive the fold. A renamed shader plus a matching checksum sidecar now fails the checked-in digest and admission check.
- The host initially allowed a fallback after certain fence failures. Loss, unexpected completion and uncertain submission now stop the adapter. Independent review checked that the prefix variant retains those protections, the exact 10-bit bound, budget checks and the full-generation lifetime. No production heap lease exists.
- The synthetic raster checks intentionally swap the channels. Every such control changed output. These tests cover six selected slots per draw set. They do not execute the D3D12 calls. A Windows-target Rust check skips native C++ and SEH compilation.

## Reproduce

From the checkout on Linux, first check patch applicability and the saved evidence with `python3 -B reports/city-bindings/verify.py`. The following commands need cached Rust dependencies, Windows target libraries, a C/C++ toolchain, DXC/DXV, spirv-tools, a CPU Vulkan ICD and validation layers as described in the linked kits. Use a fresh directory outside the checkout and enable Python assertions. No title files are required.

```sh
set -eu
out=$(mktemp -d)
kit="$PWD/reports/city-bindings"
python3 -B "$kit/mesh/check.py" "$PWD" "$out/mesh"
python3 -B "$kit/pixel_emit/run.py" "$PWD" "$out/pixel" --suite
python3 -B "$kit/pixel_host/check.py" "$PWD" "$out/pixel/amd/paired/w32-plain-0.abi" --profile amd
python3 -B "$kit/prefix_emit/run.py" "$PWD" "$out/prefix"
python3 -B "$kit/prefix_host/check.py" "$PWD" "$out/prefix"
python3 -B "$kit/verify.py" "$out/mesh" "$out/pixel" "$out/prefix"
```

Run the [independent mesh checks](mesh/README.md) and [full compiler and software replay](drivers/README.md) separately. Each report supplies additional commands and scope limits.

## Before any hardware trial

1. Finish the current main versus #64 comparison unchanged. Collect only aggregate, private coverage counts afterward. Rank eligible draws by measured cost. If none qualify, stop. A shader count does not weight draw frequency or time.
2. Trial only the mesh feature first, with identical base, environment and independent prepared caches. Prove the expected packets, root size, selected bytecode, cache reload, unchanged probes and replacement behavior. Reject a single unexplained mismatch, debug warning, device removal or missing control.
3. Before any pixel trial, implement generation ownership, prove every participating draw uses the verified PSO, table and reserved descriptor, and measure snapshots per frame. Count prefix-eligible and full-only pairs separately. Keep the original route when proof is absent. Never retry a potentially submitted draw.
4. For either trial, record CPU packet or publication time, GPU time on eligible draws and total frame time. Use repeated same-build controls and at least two warm, matched ABBA blocks, generation off, matched route and camera, plus quiet and streaming controls. Require more than baseline noise and at least 0.1 ms/frame net, unchanged images in motion, no new hitches or tail regression and no memory or stability regression. Record cold preparation separately. This is a decision threshold. Roll back to the unmodified binary and its own cache if any gate fails.
