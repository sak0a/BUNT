# A guarded native mesh count experiment

[**Exact mesh counts and shifted guest leaders**](EXACT.md) covers the comparison against #60. The [previous read and liveness experiment](READS.md) compared against #59.

This [experiment on full-EXEC leader reads](LEADERS.md) extends [the exact count and leader experiment](REPAIR.md).

Refs [BUNT #47](https://github.com/sak0a/BUNT/pull/47) and [#43](https://github.com/sak0a/BUNT/pull/43). **Experimental, off by default.** Do not promote on these results. There is no measured city coverage, GPU time, frame-rate improvement, device stability or visual parity for this change.

## Contract

`JAXE_MESH_COUNTS=guarded` recognizes a single small family before allocating output. Existing `exact` remains a separate mode. Missing or unrecognized settings keep their old behavior. An ineligible guarded program follows ordinary fixed lowering, including any pre-existing translation errors. The switch is read once per process.

* Admit native Wave32 guest triangle meshes with 32, 64 or 128 threads, both output maxima equal to group width, no guest shared memory and only one four-component position signature. No primitive attributes. No wide, leaked or revived lanes. Do not select this optimization during mesh probing or for the private relay producer.
* Match a three-block diamond. Track typed operands, SSA writes, lane masks, branch polarity and the single actual allocation message. Require exactly one writer at flat lane zero. Its M0 word must come directly from a root constant shared by the whole group. A scalar register alone does not establish that property.
* Require both EXEC restores, an otherwise unnecessary barrier and two complete ordered exports. The only interposed work allowed is selected pure lane-local arithmetic over known inputs. Match the count masks against the same word and the same flat lane. Partial vertex or primitive coverage, different input words, extra requests, aliases and unrecognized instructions fail admission.
* Emit one uniform `SetMeshOutputCounts` from the root dword. Use `V = min(word & 4095, N)` and `P = V ? min((word >> 12) & 4095, N) : 0`. The primitive field uses DXIL Ubfe. No count LDS, count barrier, primitive pre-clear or readback. The original request block has no other effects and is bypassed. For this shape only, `flat < clamped` implies `flat < raw`. Reuse the hardware flattened group index only for the proven SSA definition.
* Zero the three corners on an explicit cull or any index outside V. For literal corners test the largest once. Dynamic corners retain individual checks. Invalid corners may differ from fixed declarations that can reference unwritten positions. Driver validation alone cannot establish image parity.

## Reproduce in Linux scratch

Requires a Rust 2024 toolchain, dependencies cached for offline Cargo, C compiler, Python 3.10+, DXC and dxv on PATH with their libraries, and libz3. The measured setup used Rust 1.98.1 and libdxcompiler 1.10.2611.19. Run from this revision's root.

```sh
scratch=$(mktemp -d)
python3 -B reports/guarded_mesh/run.py "$scratch/default"
python3 -B reports/guarded_mesh/run.py "$scratch/opt" --mask 16716287
python3 -B reports/guarded_mesh/run.py "$scratch/default" --check-only
```

The runner uses fresh external two-crate workspaces, removing other workspace members and adding a test module. It runs the GFX10 parser, structural and resource passes, actual container signature parser and normal native emitter. Synthetic code and metadata stand in for the title. A Linux link shim aborts if the Windows validator loader is called. The external validator checks results separately. The runner removes inherited JAXE overrides and uses fresh processes. `--mask` controls just the optimizer mask. It does not simulate a GPU, its driver or the full launcher configuration.

`results.json` records counts and outcomes. Compare the original entry instructions, before modeling. The following cases have 128 threads.

| Synthetic shape | Fixed | Exact | Guarded | Fixed with mask | Exact with mask | Guarded with mask |
|---|---:|---:|---:|---:|---:|---:|
| Masked position | 37 | 71 | 29 | 26 | 62 | 27 |
| Nonzero triangle | 42 | 76 | 34 | 30 | 66 | 31 |
| Explicit cull | 37 | 64 | 26 | 26 | 55 | 24 |
| Dynamic packed corners | 52 | 79 | 41 | 39 | 68 | 37 |
| Wave index and second OR | 47 | 81 | 39 | 35 | 71 | 36 |

The earlier #47 lean lowering measured 61 instructions in the masked example. The guarded version saves 32 static instructions (52.5%) there under stricter preconditions. With optimization enabled the fixed masked version has one fewer instruction than guarded. Any win over that baseline would depend on actual output allocation, suppressed exports and downstream work. The instruction counts do not measure executed lanes, AMD ISA or elapsed cycles.

## Evidence and limits

* Per configuration, 28 shapes × three group sizes × three modes. Five positive shapes per size, including a wave-index export and a second unrelated OR using a reused register. The other 69 guarded outputs must match fixed **byte for byte**. Of 252 modules, 243 must pass dxv. All nine deliberately malformed missing-position modules must fail specifically on SV_Position.
* `check.py` interprets the small emitted instruction subset. `verify.py` checks handles, signature and bounds. It compares each enabled lane to analytical positions and ordered primitive triples, including varied high bits, empty counts, overflow, winding, repeated corners, explicit culls and invalid indices. The triangle check requires nonzero signed area. The wave case exposes high lane bits in Z and checks that an unrelated OR still sets W for even lanes.
* `prove.py` asks Z3 for a counterexample over the 32-bit root word and valid group lanes of the **masked fixture**. It checks the generated DXIL model for guarded and existing exact against the same contract. All 12 size/mode/configuration queries returned unsatisfiable. Eleven altered guarded listings per size and configuration were rejected, including shift, width, opcode, binding, owner, guard and corner mutations. These checks cover one modeled shape, not arbitrary guest programs, driver scheduling or the hardware instruction stream.
* During development 300 modules in the unset and legacy exact modes across both masks matched a separately compiled 703aff4 baseline byte for byte (the first 25 shapes, before the final three wave controls). The ordinary unmodified Linux test layout with the link shim and replacement shader sources passed 185 shader library tests, with eight ignored. Run library tests separately from fixture injection, since the source-key tests check the physical module tree.
* Independent review caught the initially empty signature usage mask on the real parser path. The current proof examines declared fields and actual exports. Other reviewers checked the allocation, branch bypass and lane identity. Remaining risks include the tiny recognized subset, hardware-specific allocation costs, behavior around invalid corners and changes to cache identity. A failed trial encoding Wave64 with Wave32 mask instructions stopped at an opaque lane mask. This supplies no valid Wave64 coverage.

## Launcher validation on the #50 parent

**Update for this branch.** See the [WaveSize follow-up](WAVES.md) for the partial repair, the remaining validator failures and the cross-revision checks. Guarded counts remain opt-in. The metadata change can also affect fixed and exact counts with AMD launcher settings. The following observations describe #50 at 53b83c7.

The preceding cases do **not** request explicit WaveSize metadata. A Wave32 guest and an explicit host WaveSize declaration are different. The AMD launcher at 703aff4 sets `JAXE_MESH_WAVE32=1`. From a clean checkout of that parent reproduce the additional setting with `python3 -B reports/guarded_mesh/run.py "$scratch/forced" --mask 16716287 --wave32`. The current Linux validator is expected to stop this check. Run `dxv` separately on `base/masked-128.dxil` and `guarded/masked-128.dxil` in that output directory.

DXC 1.10.2611.19's validator reported “WaveSize only allowed on compute or node shaders” on 84/84 fixed and 84/84 guarded modules. The earlier 703aff4 baseline with the first 25 shapes reproduced the same error on 75/75 and its fixed modules matched #50's fixed bytes. This includes deliberately invalid controls. Even the otherwise valid masked example fails. No other setting was changed. Verify the actual Windows validator, enabled runtime path and link behavior separately before a route. Do not waive validation or change the launcher's default in this experiment. This is a pre-existing toolchain compatibility question. No Windows crash or device loss has been demonstrated here.

## Decision before a route

Check the actual translated cache privately first. Position-only output and the exact diamond likely exclude many material shaders. Zero reference hits is plausible. Look for actual calls with two dynamic counts, their executed pipeline identities, draw weights and validated linked stages. Never substitute the synthetic pass rate for coverage. If no eligible GPU time is observed, stop. Retain the shape rejection reason and design the next proof from a paid shader.

The existing translator switch is part of the key. Removing the obsolete `lower.rs` source alias changes the translator identity even with the option unset. Budget for a one-time cache rebuild. Use a disposable per-mode data directory, train each mode independently and compare identical warm histories. Keep the original binary and cache snapshot. Roll back by restoring them and restarting with the original environment.

For a real candidate use the same release binary, A with the switch absent and B with `guarded` only. Keep the first-lane workaround, shader mask, launcher settings, native resolution, RT and frame generation state identical. Verify resolved switches and the actual DXIL loaded. Check PSO validation, depth, LOD, silhouettes, motion, shadows, missing geometry, skipped draws and device health before scoring. Use matched city and quiet diagnostics, then two full ABBA blocks without instrumentation. Seek 0.30 ms lower mean timed city draw cost beyond A/A variation and a corresponding frame-time improvement. Reject any fidelity, stability or protocol failure.
