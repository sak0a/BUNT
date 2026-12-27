# Lighting data reuse: repeat, hoist or stage the constants of a light loop

**Result: still no case for staging class 19 (`87df99711607dd60`).** Storing a group's constants once in groupshared
memory gains waves only if they would otherwise fill vector registers (VGPRs). In a synthetic light loop with raw views,
which is how the translator reads constants, another form without groupshared memory then always had as many waves or
more: take the address or the values from the first lane of the wave. Staging won waves only for typed views. What AMD's
Windows compiler does with class 19 is unknown, and that decides.

Nothing in this folder changes a shader, a default or a cache key.

## What was found

All numbers of waves and registers are **driver compiler estimates: Mesa RADV, not the Windows driver.** They compare
builds of `loop.hlsl` with 8, 32, 64, 128 and 247 constants, 16, 64 and 112 live dwords per lane, different loops and
three chips. A pair has room if the other build has fewer than the maximum of 16 waves: only there can staging gain any.
"Best without" is the best build that uses no groupshared memory: repeated loads, hoisted loads, or either with the
address or the values taken from the first lane. The columns count the pairs in which staging every constant has more
or fewer waves.

| Compiler | Views, address | Pairs | Against repeating the loads: room, more waves, fewer | Against best without: room, more waves, fewer | Best without: equal waves but more SGPRs spilled |
|---|---|---|---|---|---|
| ACO | raw, provable | 180 | 88, 0, 62 | 88, 0, 64 | 23 |
| ACO | raw, not provable | 180 | 133, 92, 0 | 88, 0, 62 | 25 |
| ACO | typed, provable | 90 | 58, 33, 0 | 58, 33, 0 | 0 |
| ACO | typed, not provable | 90 | 58, 41, 0 | 51, 12, 9 | 4 |
| LLVM | raw, provable | 180 | 157, 6, 38 | 130, 0, 119 | 14 |
| LLVM | raw, not provable | 180 | 152, 27, 34 | 130, 0, 116 | 16 |
| LLVM | typed, provable | 90 | 77, 2, 26 | 62, 0, 62 | 2 |
| LLVM | typed, not provable | 90 | 70, 12, 29 | 62, 0, 59 | 5 |

- **Raw views, address provably uniform.** ACO has the constants in SGPRs however they are loaded, so staging has no
  VGPR to save. It costs 4 or more, since a value from groupshared memory arrives in a VGPR. The LLVM backend loads them
  into VGPRs even here. First-lane values alone then gained waves in 59 of 180 pairs, staging in 6.
- **Raw views, address not provable.** Constants that the compiler hoists fill one VGPR per dword and lane. Staging
  avoids that, and so do first-lane reads, which leave the constants in SGPRs.
- **The open case** is the last column: from 64 constants on, SGPRs can run out and spill into VGPR lanes inside the
  loop. Where the waves are equal, staging trades those moves for LDS loads. These estimates cannot say which is faster.
- **Typed views (`Buffer<uint>`).** RADV has no scalar load for them, and drops a first-lane read that it can prove
  redundant. So with a provable address only staging keeps hoisted constants out of the VGPRs. Without one, first-lane
  values do it too, until they run out of SGPRs. The translator uses typed loads for some vector buffer reads only,
  never for constants (source analysis: `bufferLoad` in `emit/lower.rs`).

Staging only 8 of the constants (`SOME`, raw views, 180 pairs per compiler) never had more waves than the best form
without groupshared memory. Against repeating the loads it had more in 7 pairs with ACO and 14 with LLVM, and fewer in
10 and 27.

**When does the compiler hoist by itself?** Both backends do so if every pass reads the constant before anything can
leave the loop (`LOOP=1`: tested at the bottom, no light skipped before the reads). They leave the read in the loop if a
pass may skip it (`LOOP=0`) or the loop is tested at the top.

**Does staging replace a cheap scalar load by an LDS load?** Yes in the first row. In the others it replaces vector
loads, or registers that hold the constants all through the loop. gfx1201 with ACO, 64 constants, 112 live dwords, waves
/ VGPR need:

| Loop | Repeat the loads | Hoist by hand | Stage all | Address from first lane | Hoist, values from first lane |
|---|---|---|---|---|---|
| may skip the reads, provable | 12 / 119, 85 scalar loads in the loop | 12 / 119 | 10 / 123, 11 scalar and 16 LDS loads in the loop | same as repeat | 12 / 119 |
| may skip the reads, not provable | 10 / 125, 70 vector loads in the loop | 8 / 183 | 10 / 123 | 12 / 119 | 12 / 119 |
| always reads, provable | 10 / 121, hoisted into SGPRs | 10 / 121 | 10 / 126 | same as repeat | 10 / 121 |
| always reads, not provable | 8 / 185, hoisted into VGPRs | 8 / 185 | 10 / 126 | 10 / 121 | 10 / 121 |
| the same, two constants per step (`PAIR=1`) | 5 / 249 | not built | 9 / 157 | 10 / 121, 60 SGPRs spilled | 10 / 121, 60 SGPRs spilled |
| always reads, provable, typed | 8 / 189, hoisted into VGPRs | not built | 10 / 130 | same as repeat | 8 / 189 |

Staging is cheap in VGPRs only while each constant is used once and at once. With `PAIR=1` many staged values are needed
together, each in a VGPR. The LLVM backend also hoists the LDS loads of a loop that always reads, which undoes staging.

The other findings:

| Finding | Label |
|---|---|
| All forms compute the same bits as an independent reference: 52 builds x 12 inputs | synthetic result, lavapipe |
| Each seeded defect and each of 12 mistakes put into the loop is noticed, the defects beside clean twins | synthetic result, lavapipe |
| An 8 x 4 group at wave32 is one wave, and RADV then drops the barrier: no compiled form has a barrier instruction | driver compiler estimate |
| The four forms of the public class 4 file store the same bits in 6 synthetic scenes. 178 of its 247 staged dwords matter there | synthetic result, lavapipe |
| Effect on a real card | not measured |

Class 4, driver compiler estimate. The two backends disagree, and it says nothing about class 19, whose loop may be of
another kind.

| Form | navi21 ACO waves / VGPR need / SGPR spill | gfx1201 ACO | gfx1201 LLVM waves / VGPR / VGPR spill / scratch B |
|---|---|---|---|
| shipped (247 dwords staged) | 6 / 148 / 25 | 10 / 143 / 46 | 6 / 232 / 0 / 0 |
| hoisted into locals | 6 / 140 / 415 | 10 / 118 / 459 | 5 / 256 / 116 / 14848 |
| each use loads again | 7 / 126 / 171 | 10 / 118 / 202 | 5 / 256 / 8 / 1024 |
| view slots load again, rest staged | 6 / 148 / 87 | 9 / 143 / 111 | 7 / 216 / 0 / 0 |

## When staging is legal

A dword read in a loop may be read once per group instead only if all of these hold.

1. The view is read-only and the program writes no buffer: a writable view may cover the same memory. Image writes must
   not share it either. No other queue, copy or CPU write reaches it during the dispatch. The list words (t252) are
   written once. Constants read through the heap's raw view have no such guarantee: that is the title's own memory.
2. The address is one value for the whole group: root constants, literals, the group id, and reads that qualify
   themselves.
3. The read is in bounds even for a tile, lane or light that skips it today. The `guard page` controls show the fault:
   an empty tile makes every form that reads ahead of the loop touch what the plain form never does.
4. Exactly one group barrier with the groupshared fence, which every lane reaches: before any return, not in a loop, not
   behind a branch that lanes take differently. All stores before it, all loads after it, and a store for every dword
   that is loaded. Dispatches always launch whole groups.
5. Total groupshared memory within 32 KiB. Group shape, wave size, clamps and loop guards unchanged.

First-lane reads need 2 for the wave, and 1 and 3 where they also move the read. If 2 is false they return another
lane's value without any fault, as the `address differs` control shows. A wave has 8 lanes on lavapipe, 32 on RADV.

A missing barrier shows on lavapipe only if one lane stores for the others, and only in the first group that a thread
runs: groupshared memory keeps the values of the group before, and every group stores the same. The control therefore
lights every tile. If every lane stores every value, no run there can show it, so `audit.py` refuses it statically.

## Smallest missing test, on the operator's machine

    python3 -B audit.py --dxc PATH class19.dxil

It prints counts and a verdict, no code, names or addresses. For every loop:

- `fixed` reads repeat one group-wide address. Of these, `fixed_host_tables` are t252 to t255 in space 1, which the
  RX 9070 XT path of the translator already moves out of loops. `fixed_constant_rows` read a root constant buffer.
  `fixed_typed` go through typed views.
- `fixed_every_pass_dwords` are what a compiler may hoist itself, out of `fixed_distinct_dwords`.
- `moving`, `unproved` and `writable_view` reads do not qualify.

Then compile that DXIL with AMD's offline compiler (Radeon GPU Analyzer) for the RX 9070 XT (`gfx1201`). Read VGPRs,
SGPR and VGPR spills, scratch, and where and how the constants are loaded.

**Stop before any gameplay run if one of these holds**

1. The audit says `empty`, or all `fixed` reads are host tables. `refused` is not a rejection. It names what must be
   disproved by hand before anything may be staged.
2. AMD's compiler loads the constants with scalar loads (`s_buffer_load`, `s_load`), in the loop or in front of it, and
   spills nothing. That no constant loads are left in the loop settles nothing alone: they may fill VGPRs now.
3. The constants are in VGPRs, and a private build with first-lane reads is as good as staging. Then that is the smaller
   change. Do not count on `JAXE_UNIFORM_LOADS` for it: the optimizer that the RX 9070 XT path uses removes each
   first-lane read whose operand it proves uniform (`fold_uniform_wave_reads`, source analysis).
4. A private build with the qualifying dwords staged has no more waves, no less scratch and no fewer spilled SGPRs in
   the loop than the better of the build of today and the one with first-lane reads.
5. The time cannot matter. Measure class 19 alone: `Tc` GPU time per frame, with frame time `Tf`, and `e`, the share of
   `Tc` that the frame waits for. Removing a share `r` of the pass saves at most `r * e * Tc`. A gameplay comparison
   needs `m = max(3 %, full range of the baseline)`, so it needs `r >= r0 = m * Tf / (e * Tc)`. Reject if `r0 >= 1`:
   deleting the pass would not show. Reject too if only waves improve, `w0` to `w1`, and `r0 > 1 - w0 / w1`: throughput
   grows no faster than the waves in flight. For scale: [#43](https://github.com/sak0a/BUNT/pull/43) reports a mean frame
   of about 14.4 ms on the full route, so `m * Tf` is at least about 0.43 ms. If `e * Tc` is below that, stop here.

`Tc` and AMD's compiler output are both missing today. Static counts do not predict `r`, they only cap or rule it out.

## Reproduce

    python3 -B reports/lighting-reuse/run.py                  # everything, about two minutes with 3 jobs
    python3 -B reports/lighting-reuse/run.py execute audit    # also: compile, class4. Each about a minute or less
    python3 -B reports/lighting-reuse/run.py compile --sweep 8 32 64 128 247      # the first table, about 20 minutes
    python3 -B reports/lighting-reuse/test_kit.py             # Python parts only, no toolchain

The last table of `compile` counts the pairs per kind of loop, `BEST` is "best without". `--sweep 8` alone takes two
minutes.

Used: DXC 1.10.2611, SPIRV-Tools 2026.5, Mesa 25.2.8 (RADV with ACO, or with LLVM 20.1.2, and lavapipe), GCC 13.3,
Vulkan 1.3.275, Python 3.13. RADV compiles through its null device, no card is involved.

Files: `loop.hlsl` the synthetic loop, `reference.py` its rules, evaluator and inputs, `class4.py` forms and scenes
derived from the file in `shaders/replace` at run time, `vk.cpp` compile and dispatch, `isa.py` census of RADV listings,
`flow.py` dominators and loops, `audit.py` census of DXIL, `audit_cases.hlsl` shapes for it.

## Limits

- SPIR-V was run. The DXIL of the same source was validated and audited, not run. RADV saw the loops as written. In DXIL
  they are already tested at the bottom, so AMD's Windows compiler may hoist where RADV did not.
- The synthetic loop is not class 19. Sizes, the kind of loop and the number of uses were varied because its real ones
  are unknown. The counts of pairs weigh these cases equally and say nothing about how common each is.
- The typed form was compiled, never run. The clamp of byte offsets near 2^31 is not exercised by any input.
- `audit.py` refuses what it cannot prove, so `refused` is not proof that staging is wrong.
- 69 staged dwords of class 4 had no effect in the scenes, among them most of its shadow lines.
- LLVM on navi21 reaches scratch through buffer instructions, which count as VMEM in the tables.
