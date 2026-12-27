# Independent review of the root-word trials

Keep the trial synthetic. If the packed word has a provably immutable final value and there is a legal reservation, the late two-field variant merits a closer look. In the native translated guarded fixture it saved 1–4 static instructions on each of 12 configurations per reservation. The early two-field guarded variant ranged from saving one to adding one. For the unguarded chain at first dword 8 the late variant sometimes added an instruction. In all 48 original vs enlarged-layout controls the mesh machine words matched. These results narrow the earlier HLSL forecast. Estimates of native Windows performance remain unsupported.

## Independent falsification

* I traced both operands of the real emitted typed heap fetch through its DXIL integer data flow, handle, b0 binding and channels in the 30 synthetic fixed Wave64 branch and chain outputs. Z3 found no slot or element discrepancy for any pair of 32-bit root word and group ID under the stated CPU encoding. The addresses are checked even on the skipped branch. A deliberately broken CPU path returning two zeros produced counterexamples on **all 24 rewritten outputs**. The six controls were unchanged.
* The census was tested on a separate synthetic DXC listing from the unmodified branch fixture. The origin was made a second load of the same or another channel. Among 384 text probes varying b0 row and channel, slot origin, space, group dimension, heap flag and mask, only the one matching combination was recognized. No mutants were submitted to DXC, a driver or hardware.
* These tests check address equivalence under a supplied publication contract and syntactic classification. They do not prove that the host follows the contract, that heap contents are stable, that a padding channel is free, that the physical resource is immutable, or that a scene executes this branch.

## Integration blocker

The synthetic hook explicitly adds user data as Constants in slot 3. BUNT #64's draw.rs user_value obtains those constants from guest root state and substitutes zero for missing slots or dwords. The CPU fixture computes an independent vector. There is no live path publishing it. The additional reads can be present in translation metadata even when an operand check later declines a substitution. A byte-identical inactive DXIL fixture alone cannot prove absence of host-side binding work.

Before a runtime experiment, use a real host-derived field, establish the exact source word after root overrides and any spill adjustment, stamp both derived fields from the same immutable snapshot, and invalidate them on every relevant change. Refuse untracked indirect writes, stale or absent data, overlap, unknown layout, and insufficient root space. Keep the original program in those cases. A guessed slot, observed padding, or a zero-filled fallback is unsafe. The late post-optimization rewrite additionally relies on the slot and element bounds the old masks provided. It cannot safely accept arbitrary replacement values.

## Reproduce

Use Python with assertions enabled, DXC and libz3.so.4. OUT is the directory of the predecode output folders, such as fixed-0-control. CENSUS contains mesh_windows.py. These scripts consume only the synthetic fixtures.

```sh
python3 -B audit.py "$OUT"
python3 -B census_mutants.py "$CENSUS" "$OUT"
```
