# Fixed Wave64 mesh exports

The baseline computes a cull bit, compares three decoded indices with the vertex limit and selects zero separately for each corner. For a power-of-two limit a single forbidden-bit test works on the packed word. A single select then supplies all three indices. The effective limit is the smaller of the vertex capacity and number of vertex-writing lanes. Bit 30 is ignored, bit 31 always culls, and the edge policy determines whether the top bit of each field is part of the index.

This experiment only changes native guest Wave64 fixed counts. It leaves the pre-clear, order, guards, output counts, barriers and slot ownership alone. Static literals, non-power-of-two limits, exact mode (including fallback), probes and the private compute relay keep the original path. Guest wave width describes the translated program. It does not impose a physical wave size on the host.

## Reproduce the synthetic comparison

Use Linux with a C compiler, Python 3.10+, Rust/Cargo (tested with 1.98.1), DXC and dxv (1.10.2611.19) on PATH and Cargo dependencies available offline. Start in the candidate checkout. Use fresh scratch paths without spaces. The script copies two crates into each scratch workspace, adds synthetic guest programs in test code only and links aborting stubs for Windows-only loader functions. It validates outputs externally. No game files or GPU are needed.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/base" 703aff4925589195a9a1145e29b9709be2002028
python3 -B reports/wave64/matrix.py "$scratch/base" "$scratch/results"
```

An empty Cargo cache can be primed first with `python3 -B reports/wave64/run.py "$scratch/base" "$scratch/prime"`. Run the matrix against the packed-only commit. It writes `changes.csv` and keeps all inputs and outputs in scratch. The counts are non-comment lines in the DXIL entry body, including terminators. They are static compiler diagnostics.

| Synthetic fixed guest Wave64, 128 threads, effective mask 16712191 | Baseline | Packed |
|---|---:|---:|
| Dynamic triangle | 44 | 37 |
| Earlier literal cull then dynamic triangle | 49 | 42 |
| Reversed-bit cull and later conditional triangle | 50 | 43 |
| Index word supplied through shared memory | 49 | 42 |

The matrix checks program widths, 32/64/128 threads, both edge policies, two count modes, width request present/absent and four optimization settings. 288 of 2,976 pairs changed, all smaller. The other 2,688 were byte-identical. Every changed output passed dxv. There is a pre-existing validation error on the explicit Wave32 guest width controls. The harness requires that specific diagnostic in both arms. Never use these controls as a runnable profile.

## Promotion criteria

Keep separate cache roots. The translation source key changes globally. Budget for cold retranslation, warm each arm separately and verify identical inputs, effective flags, resolution and route. Establish activation and PSO acceptance on the target shaders before timing. Require matching primitive counts, ordered geometry, depth, motion and color at the same camera. Compare two warmed ABBA blocks on dense and quiet routes, interleaving a repeated baseline to estimate noise. Measure whole-frame GPU and CPU time, tails, affected draw timings and submission stalls separately. Reject device loss, visual differences, new diagnostics, tail regressions or a whole-frame improvement below noise. A working promotion threshold is 0.1 ms/frame beyond the repeatability band in both blocks. A shorter shader can still be throughput-neutral. Roll back using the baseline executable and its own cache.
