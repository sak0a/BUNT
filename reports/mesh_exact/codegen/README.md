# Exact mesh counts in native DXIL

**Offline experiment at `703aff4925589195a9a1145e29b9709be2002028`.** No renderer or cache changes. The stock exact path emits two consecutive thread-group barriers at a single allocation join on these inputs. Reusing the first and omitting an unused export flag reduced the 128-thread masked fixture from 71 to 61 static DXIL entry instructions. It still costs more entry instructions than the 37-instruction fixed path. **City time saved is unknown.** Static counts say nothing conclusive about driver optimization, occupancy or the cost of downstream mesh outputs.

## Reproduce in Linux scratch space

Use the repository root, an offline Cargo cache for the two crates, a C compiler, Python 3.10+, Rust with edition 2024, and Linux DXC with `dxc` and `dxv` on PATH. The run used rustc 1.98.1 and libdxcompiler 1.10.2611.19. The checker expects that disassembly format. Leave the scratch subdirectories absent on the first run.

```sh
out=$(mktemp -d)
python3 -B reports/mesh_exact/codegen/run.py "$out/main"
python3 -B reports/mesh_exact/codegen/wide.py "$out/wide"
sha256sum "$out/main/summary.json" "$out/wide/coverage.json"
```

Append `--check-only` to either Python command to revalidate its emitted modules. The JSON files contain the individual container hashes. Reference SHA-256 values in command order are `50fa2eddb3cb4219cf889646caeec303cb08c5f765a711c338fc4274876ec840` and `465f3a686bec23d9ef24f093c424d7e2e749a0cd5e917807df8912a23a4813a3`.

The runner copies the two crates and verifies the emitter source hashes. A scratch-only Rust unit test constructs synthetic GFX10 wave32 mesh inputs, runs the native decoder, control flow, resource tracking, I/O analysis and `emit::lower::lower`, and saves the real DXIL containers. It supplies a position-only signature directly. The Linux link stubs abort if the Windows validator loader runs. Each mode uses a new process with inherited `JAXE_*` settings removed. Only the scratch source is edited. Every emitted module goes through Linux `dxv` and `dxc -dumpbin`.

## What changed in scratch

The source locations below refer to [lower.rs](../../../crates/jaxe-shader/src/emit/lower.rs) at the pinned revision.

1. **Base** leaves `JAXE_MESH_COUNTS` unset. **Exact** sets it to `exact` with stock lowering. Lines 3955–4043 select a later common barrier for qualifying request blocks and reserve two LDS dwords. Lines 8275–8345 communicate the packed word and an export flag, then clamp counts and optionally initialize all primitive indices with culled triangles.
2. **Sync** changes only the second barrier at lines 9628–9689. The normal barrier handler already emits group sync with a shared-memory fence at the count site, even without guest LDS. A local marker records that emission for this invocation only. The separate barrier stays if the normal handler did not run. The checker requires exactly the adjacent duplicate to disappear in the disassembly and preserves a second independent guest barrier. Only mode 9 was exercised. A UAV fence with mode 11 and the fallback if the normal handler is skipped need separate coverage.
3. **Lean** adds a conservative scan for any export in the request-dominated blocks. With none, no instruction in that region can set the flag at line 16757. Keep only the request word and omit the flag load, store and dead conditional preclear. The original two-dword admission check stays. The prototype uses the final scratch LDS size to recognize this specialization. Use explicit metadata if later passes can grow the allocation. A request-region export retains both words and produces byte-identical output to sync.

## Observations

The main matrix passed validation for 108 emitted modules and 2,484 modeled groups. Each cell below is the static entry instruction count for 128 threads, including branches and return. The right column is the number of group barriers for the same four modes in order.

| Input | Base | Exact | Sync | Lean | Barriers |
|---|---:|---:|---:|---:|---|
| Main | 24 | 64 | 63 | 54 | 0 / 2 / 1 / 1 |
| Guest masks exports by count | 37 | 71 | 70 | 61 | 0 / 2 / 1 / 1 |
| 1 KiB guest LDS | 29 | 68 | 67 | 58 | 1 / 2 / 1 / 1 |
| Two guest barriers, 1 KiB LDS | 30 | 69 | 68 | 59 | 2 / 3 / 2 / 2 |
| Request-region export | 25 | 65 | 64 | 64 | 0 / 2 / 1 / 1 |
| Two requests in the same block | 24 | 66 | 65 | 55 | 0 / 2 / 1 / 1 |
| No common barrier | 24 | 24 | 24 | 24 | 0 / 0 / 0 / 0 |
| Uniform request dominating barrier | 9 | 9 | 9 | 9 | 0 / 0 / 0 / 0 |
| Full 28 KiB guest LDS | 29 | 29 | 29 | 29 | 1 / 1 / 1 / 1 |

All three fallback shapes were byte-identical across modes at 32, 64 and 128 threads. For admitted shapes the extra LDS was 8 bytes in exact and sync, 4 bytes in lean unless the request region exported. For example, with 128 threads, 64 requested vertices and 32 requested primitives, the masked base performs 128 primitive clears and 32 real index writes. Exact keeps the 32 writes and skips the clears on this path. Both write 64 positions. The requested counts are synthetic. Neither their distribution nor the frequency of eligible city draws is known from this experiment.

The small interpreter checks each lane's allocation, output indices, values, slot bounds, shared-memory addresses, owners, contents and barrier rendezvous. It exercises 23 packed words per module, including empty, partial, overflowing and each single-bit count pair. Removing the sole sync barrier, changing 4095 to 4094 or 255, and shifting by 11 instead of 12 were each rejected in mutated disassemblies. A separate reviewer matched the sync and lean traces for the 18 admitted cases and confirmed the nine fallback cases and the wide negative control.

## Correctness limits and stop conditions

* The main matrix sets both maxima equal to the thread count. Its single request lane is deliberately constructed. The uniform case falls back because there is no later join outside the request region. The repeated same-block request passes admission because the filter counts blocks. It writes the same word twice from the same lane. This does not establish safety for multiple writers, conflicting counts, no active writer, or a different send message preceding the request.
* `wide.py` tests six additional validated modules and 30 groups with primitive capacity twice the thread count. For 128 threads, three vertices and 129 requested primitives, stock exact declares 129 and writes only slots 0–127. At 256 it leaves 128 slots unwritten. The base initializes all 256. Lines 8313–8345 cap primitive counts at the declared maximum, while lines 17051–17131 emit one index triplet per active lane in this shape. This adversarial input deliberately requests more than it exports. The test reproduces a missing coverage guarantee. Its incidence in game shaders is unknown. An EXEC mask can also leave holes below the thread count. Require complete output coverage or fall back.
* Main intentionally overexports before count limiting. The masked control constrains EXEC, but with one or two vertices and a positive primitive count the fixed path can reference unwritten vertices. Exact culls these triplets. All positions coincide, so no triangle has visible area. The probe checks the two changes against stock exact semantics on the listed inputs. It cannot establish baseline visual parity, correctness for arbitrary shaders or hardware speed.
* Before considering an engine change, verify one initialized request per group, disjoint LDS, full vertex and primitive coverage, compatible shared and UAV fences, cache separation, and matching visible geometry and motion. Count actual prepared and bound exact variants and time affected draws separately from controls. Require matched warm city and streaming runs, cold and warm cache tests, frame tails and device health under the repository performance protocol. A driver may already remove redundant operations. Hold on any output discrepancy or missing evidence.

## Independent admission experiment

Run after the two controls above, using a fresh third scratch path.

```sh
python3 -B reports/mesh_exact/codegen/admission.py "$out/filtered" "$out/main" "$out/wide"
sha256sum "$out/filtered/admission.json"
```

The scratch filter starts from stock exact and adds two requirements. Declared primitive capacity must fit the lane count and the request block must contain exactly one `s_sendmsg`. This is independent of sync and lean. All 30 generated containers passed `dxv`. The six wide and duplicate cases now matched the corresponding fixed containers byte for byte. Fifteen remaining dynamic cases matched stock exact and nine existing fallbacks matched both. An independent binary comparison confirmed all 30 outcomes. The reference digest is `9df205aeb6050d4750d8033b54535f59249b1bc4b9ffa81ea9bfa218a3ba71bc`.

This can reject a harmless extra message or a wide declaration whose real requests are always small. It cannot prove the one request executes, who writes it or whether every active slot is initialized. Do not copy the edits into a shipping cache. Any future integration needs a fresh review of `key_sources.rs` and shader invalidation rules as well as output coverage.
