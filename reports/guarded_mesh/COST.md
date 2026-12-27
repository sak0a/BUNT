# Reducing the cost of fixed mesh position checks

> Reproduce this earlier comparison at [74b87626](https://github.com/sak0a/BUNT/tree/74b87626e4cd850ec44844b7b89e472264fdf710). See [One final index write for fixed mesh triangles](SINGLE.md) for this branch.

This comparison starts at [#55](https://github.com/sak0a/BUNT/pull/55) (`61bd23e354d3e3135757f49e7411b83e5a780582`). Keep the geometry fix in both arms. Changes can affect the normal fixed path and guarded fallback. There is no new switch.

## Design

Resolve the position predicate once for an eligible terminal block. Use its result only after the proved position export in the same block. When the exact SSA definition reconstructs a flattened thread index using the wave register and the local lane, reuse the native thread ID. Refuse ambiguous root parameters, overwritten inputs and overlapping output rows. No allocation inference follows from that identity.

For three dynamic corners with capacity `n` and writer count `v`, a strictly increasing ordinal `f` permits one comparison.

```text
f(max(a,b,c)) < min(f(n), v)
```

For the supported spaced index, `f(j) = j + (j >> 5) * ((1 << shift) - 32)`. The maximum is 520,093,727 for a 10-bit index at shift 24. Plain unsigned multiply-add suffices. The local ordinal wraps. With threshold one, `(0,1,32)` must fail even though the last raw corner maps to zero. Map all corners before reducing local ordinals. Check capacity separately using a packed mask only for a power of two, otherwise compare the maximum raw corner. Keep edge flags, the explicit cull bit, the probe's invalid-versus-intentional distinction and every pre-clear.

## Static results

DXC 1.10.2611.19, `JAXE_SHADER_OPT=16716287`, no width request, fixed counts, 64 threads. Counts include the instructions in the printed DXIL entry body. These are synthetic inputs. They give no estimate of AMD cycles or saved city milliseconds.

| Fixture | #51 | #55 | Candidate |
|---|---:|---:|---:|
| masked | 26 | 29 | 24 |
| triangle | 30 | 33 | 28 |
| dynamic | 39 | 45 | 33 |
| local_dynamic | 40 | 49 | 38 |
| spaced_dynamic | 40 | 58 | 38 |
| spaced_shift | 26 | 29 | 26 |
| alias | 21 | 24 | 24 |

At that mask, 75 of the 78 fixed listings with added cost in #55 reached or beat #51. For guarded counts the result was 63 of 66. Both include the same three `alias` cases at 32, 64 and 128 threads. The two independent predicates still require a conditional index write. With words `0x1000` and `0x1001` the same slot must get a second write, respectively `(0,0,0)` and `(0,1,2)`. Skipping the first of those writes can preserve a stale earlier triangle or lose a probe event. This case has no flat index to reuse. Independent review recommended retaining the check.

Across all 119 fixed listings, 84 shrank by 3–20 instructions, 35 stayed level. In guarded mode 69 shrank and 50 stayed level. No listing added barriers. Container sizes can grow by up to 24 bytes even at this mask. With the shader optimization variable unset, changes saved 4–26 instructions where applicable. With mask `0`, 12 fixed and 12 guarded listings added **one** instruction each versus #55 (`spaced_far`, `spaced_shift`, `spaced_word` and `wave_shift`). Include this configuration when checking translation cost. All 714 exact-mode comparisons across masks and requests were byte-identical.

## Reproduce

Use the [Linux scratch setup](README.md#reproduce-in-linux-scratch), Python 3.12, Rust 1.98.1, cached Cargo dependencies, DXC and dxv. From this checkout use a new directory outside the repository. The fixture suite injects a test module only into scratch copies. Run ordinary source-key tests on the unmodified crate layout separately.

```sh
p=reports/guarded_mesh
t=$(mktemp -d)
git worktree add --detach "$t/parent" 61bd23e354d3e3135757f49e7411b83e5a780582
git worktree add --detach "$t/original" af76d6111c164ad216b4a7aef3197980fc2e1afe
for m in 16716287 unset 0; do
  python3 -B "$p/wavecheck.py" "$t/parent" "$t/new-$m" --mask "$m"
  python3 -B "$t/parent/$p/wavecheck.py" "$t/original" "$t/old-$m" --mask "$m"
  python3 -B "$p/cost.py" "$t/new-$m" --mask "$m" \
    --original "$t/old-$m/reference" > "$t/cost-$m.csv"
done
```

The optional original column uses the prior comparison and verifies the common #55 midpoint. The comparison with #55 alone needs only the first command in the loop and `cost.py` without `--original`.

Across 119 fixtures × three count modes × two width settings × three masks, 918 of 2,142 pairs changed. The differential model checked 2,592 groups, 193,536 lanes, 71,293 distinct-corner writes and 26,290 zero triples after excluding mandatory pre-clears. The model checks ordered writes individually. It does not simulate rasterization. The expected width failures and deliberately incomplete positions must still reproduce. Failing dxv for a shader used by a workload blocks that workload.

**Hold for hardware.** First count shader and pipeline matches in a private local replay, including the actual effective width request. Reject new validator errors, missing draws, position or winding differences, depth or motion changes and unstable devices. Only time matched, active scenes after these checks. Compare independent warm caches, shader creation, storage, city GPU time, frame tails and a quiet control. Rebuild #55 with its matching cache to roll back.
