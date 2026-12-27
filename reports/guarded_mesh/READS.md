# Repeated and unused first-lane reads

> Reproduce this historical comparison at [#60](https://github.com/sak0a/BUNT/tree/ee78f251fa5d9321ff837451a46a9fa2f976cc9a). See [EXACT.md](EXACT.md) for the current results.

The reference is [BUNT #59](https://github.com/sak0a/BUNT/pull/59) at `60c9bce094ce0a1c2d281f2983451e3b4c527c10`. This changes native mesh lowering under a Wave32 request, including requests made by a launcher. It adds no switch. Hardware validation is pending.

## Why the scalar can change

A full guest group of 32 lanes starts at `flat & !31`. At flat thread 32, the first value of `flat` is 32, the first value of `flat >> 1` is 16 and the first value of `local | 7` is 7. A single host wave can contain both guest groups. Reusing the first result for the next read, even when both write the same scalar register, can change the image.

Carry one plan per SSA destination. Keep the existing [leader identities](LEADERS.md) and match each to the exact SSA producer. The setup must be straight-line, pure and fully active. Seed liveness with the position and primitive values and **every** tail instruction read. Follow uses backwards, including through conversions and dependent reads. Substitute zero only for results proven unreachable from all of these uses. This prevents a dead intrinsic declaration from affecting the width decision, even with optimization disabled.

One live unrecognized source can use the existing private exchange after the guest and count storage. A second publication could overwrite the first before every consumer has loaded it. Decline the entire proof if two exchanges would be needed or scratch is insufficient. Leave the final operation check, count proofs and unsupported wave operations intact.

## Offline evidence

The original 156 position-complete mesh cases from #59 retain their denominator. With optimizer mask `16716287` and the width request, fixed and guarded acceptance rose from 147 to 150. Ordinary exact rose from 126 to 132. All three `twice` and three `dead` exact cases now validate. The optimizer already removed the three dead reads on the fixed path at this mask.

The expanded comparison adds ten shapes at 32, 64 and 128 threads. The table excludes two compute controls and three intentionally incomplete positions from the 191 inputs. Entries count **accepted position-complete fixtures out of 186**, with the width request.

| Mode | Parent at 16716287 or unset | Parent at 0 | This change, all masks | Remaining exclusions |
|---|---:|---:|---:|---:|
| Fixed | 153 | 147 | 174 | 12 |
| Guarded | 153 | 147 | 174 | 12 |
| Exact | 129 | 129 | 156 | 30 |
| Diagnostic recovery | 138 | 138 | 165 | 21 |

Across 4,584 synthetic pairs, 4,260 were byte-identical including all 2,292 without a width request. Of 324 changed containers, 300 lost a width rejection and 24 already validated with identical disassembly. Configurations repeat shaders. The fixed exclusions are partial execution, an aliased shared store, an unproved live source at capacity and two live exchanges. Ordinary exact also retains six other shapes including three ambiguous count cases. Keep diagnostic recovery out of gameplay.

At each mask the model checked 234 listings, 3,276 groups and 279,552 lanes. The primary mask also rejected 600 injected errors. Separate checks compared the original fixture bytes and verified group boundaries, physical register reuse, discarded conversion chains, two live results and primitive-only dependencies. These checks cover the fixture vocabulary.

## Cost and limits

Of the changed pairs, 288 added no barrier. Of those, 228 kept the same static entry instruction count and 60 saved one at mask 0. The remaining 36 mixed `pair_exchange` pairs needed one group barrier and 4, 8 or 16 bytes of private storage. Relative to the **rejected** parent they added six static instructions in fixed or guarded mode and seven in exact or recovery at the primary and unset masks. They added nine at mask 0. The goal here is correct translation. Driver code, register pressure, CPU compilation overhead, draw frequency, time and visual parity remain unmeasured.

## Reproduce

From a clean checkout of this head on Linux use Rust 2024 with cached dependencies, a C compiler, Python 3.10+, libz3 and Microsoft's DXC and dxv on PATH. The comparison used Rust 1.98.1 and libdxcompiler 1.10.2611.19. Use a fresh scratch directory outside both trees. The generator injects the same test fixture into scratch copies of both revisions.

```sh
t=$(mktemp -d)
git worktree add --detach "$t/parent" 60c9bce094ce0a1c2d281f2983451e3b4c527c10
for m in 16716287 unset 0; do
  python3 -B reports/guarded_mesh/wavecheck.py "$t/parent" "$t/output-$m" --mask "$m" || exit 1
done
```

Before deployment validate the complete private mesh corpus and actual PSOs under the deployed launcher. Check mixed sources and boundaries 31/32, 63/64 and 95/96 against a trusted image and motion reference. Record draw coverage, cold compilation and stable warm runs separately. Block a mode on any used shader failure, missing draw, color, depth or motion mismatch or device instability. Restore the pinned #59 binary and matching isolated cache to roll back.
