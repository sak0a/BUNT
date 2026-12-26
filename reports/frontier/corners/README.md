# Test a packed triangle guard in the native mesh emitter

The native [primitive export](../../../crates/jaxe-shader/src/emit/lower.rs#L17078) checks three corners against the number of writable vertices. This probe borrows [the emulation predicate](../../../crates/jaxe-shader/src/emit/mesh_emu.rs#L110) for fixed power-of-two limits. A lane can reject the whole word first and then extract the three indices from one selected value.

At limit N, a field is invalid if any field bit above N−1 is set. Replicate those forbidden bits at offsets 0, 10 and 20 and include bit 31. Ignore bit 30. Select zero on any match. The capacity is the smaller of the vertex maximum and lane count. Both existing edge-bit policies are covered. Nonpowers keep the general comparison. The injected branch excludes exact counts, dynamic limits, the relay output path and mesh diagnostics. It retains the output guard and zero-area initialization. Emulation uses its own path.

## Reproduce the emitter check

From the checkout root on Linux with Python 3.10+, cached Cargo dependencies, Rust 1.98.1, DXC 1.10.2611.19 and dxv on PATH, run

```sh
python3 -B reports/frontier/corners/run.py "$(mktemp -d)/fixture"
```

This creates a temporary two-crate workspace. It appends the same test to both builds and inserts [fast.rs](fast.rs) only in the second. Linux cannot link the Win32 validator loader pulled in by unrelated crate tests. The test-only symbols abort if called. Each module is validated externally with dxv. No runtime, game content or cache is built or altered in the checkout.

A synthetic GFX10 primitive export reads the first user root constant in s8. It stays dynamic through a constant-buffer load. The fixture has identical vertex positions. The check is arithmetic and does not render these triangles.

- The scalar proof extracts the actual mask helper. It checks 1,105,920 combinations, 496 unsupported capacities across the two field policies and 34 deliberately faulty results. The model goes up to 256, above the native 128-lane limit.
- Four mesh layouts under two edge settings produced 16 DXIL containers including baseline. All passed dxv. The narrow interpreter reads the expression that supplies the last three arguments to the final EmitIndices. It checks both versions against an independent reference for 18,432 words per case, or 147,456 comparisons. Unknown operations in that expression fail the test.
- At maximum/lanes 128/128, 192/128 and 64/64 the expression went from 15 DXIL operations to 8. Both 96/128 controls stayed byte-identical with 15 operations. Counts exclude the source load, output operation and other shader work. The interpreter checks only this slice, not arbitrary DXIL or every control-flow path.

## Separate compiler experiment

This optional cross-check uses a varying synthetic HLSL mesh program with lane and group inputs. It compares three SPIR-V versions through Mesa RADV null. It does not feed DXIL to a Vulkan driver. For the compile-only Vulkan harness and color fragment stage, use the outputs from [the linked-material fixture at 02edc55](https://github.com/sak0a/BUNT/tree/02edc55f7b4288223b85c4ab58ae2ffcfa7991c3/reports/frontier/pairs) in another worktree. Set MESH_OUT to its scratch output directory. With DXC, spirv-val and spirv-dis on PATH, use

```sh
scratch="$(mktemp -d)"
cp "$MESH_OUT/raster" "$MESH_OUT/color.spv" reports/frontier/corners/compiler/* "$scratch/"
python3 -B "$scratch/compare.py" /usr/share/vulkan/icd.d/radeon_icd.json
```

The left value is the original. The middle uses one select before extraction. The right uses the same packed predicate and three selects after extraction. The last variant is only a compiler countercheck. Both field masks gave the same counts.

| Target | Lanes | Static mesh instructions | Compiler latency estimate | Compiler inverse throughput estimate |
|---|---:|---|---|---|
| NAVI21 | 64 | 102/98/100 | 201/190/191 | 63/55/61 |
| NAVI31 | 64 | 65/62/63 | 383/389/383 | 42/36/40 |
| GFX1201 | 64 | 65/62/63 | 383/389/383 | 42/36/40 |
| NAVI21 | 128 | 150/145/148 | 275/266/265 | 76/69/74 |
| NAVI31 | 128 | 100/95/96 | 468/473/468 | 50/44/48 |
| GFX1201 | 128 | 103/100/101 | 470/476/470 | 50/44/48 |

The single select saved the most instructions. On NAVI31 and GFX1201 its modeled latency increased even as modeled inverse throughput fell. Moving the selects after extraction preserved baseline modeled latency on both. Pixel instruction bytes, allocated registers, LDS, scratch and reported subgroups per SIMD stayed unchanged. None of these estimates measures elapsed time.

## Decision and limits

Keep this outside production. Count actual eligible exports by pipeline, including exact-count exclusions. Compare native driver output first. Drop the idea if a driver already folds the check or eligible draws barely register. For a future opt-in test, isolate shader and pipeline caches and invalidate changed translations. Test malformed indices, edge flags, exact counts, diagnostic and relay paths, moving geometry, shadows, discard, depth, camera motion and device health. Require separate matched city and quiet runs with tails and no dropped draws. Static instruction savings cannot establish a frame-time change.
