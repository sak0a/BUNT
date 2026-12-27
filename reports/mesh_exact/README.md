# How much city work could exact mesh counts change?

**Hold.** [Windows checkpoint #43](https://github.com/sak0a/BUNT/blob/2306f6b48454c33296d41ede29f09c804b50ce7e/reports/windows/README.md) found 15 real mesh and material combinations that could build. It reported no matched exact-count drive. The 1.958 ms difference in draw time between city and quiet includes extra geometry, shading and other work. It does not measure removable padding. No comparison in that checkpoint qualified for warm scoring.

This directory contains offline experiments and a generator for a separate diagnostic build on `703aff4925589195a9a1145e29b9709be2002028`. No change to shipping code, launcher, settings, dependencies or cache keys. Use Python 3.10+ and a trusted checkout. Keep private captures, binaries and listings outside Git.

## Evidence and risk

* **High confidence on the generated cases.** The [native lowering study](codegen/README.md) uses real BUNT lowering with synthetic inputs. A masked 128-lane example at 64 requested vertices and 32 primitives eliminates 128 index clears while retaining 32 index writes. It also grows from 37 to 71 static DXIL entry instructions and adds two group barriers. Two scratch optimizations bring this to 61 and one barrier. The driver may already remove redundant operations. Work saved downstream depends on the distribution of requests.
* **High confidence on a counterexample, unknown in the game.** At 128 lanes and primitive capacity 256, one synthetic shader requests 129 primitives and only writes 128 slots. Stock exact still passes DXIL validation. At 256 requested, 128 are unwritten. Stock fixed initializes all slots on this shape. A second example issues the same request twice from one lane. Stock counts request blocks rather than individual instructions. A scratch admission filter returns both shapes to fixed lowering. An EXEC mask can leave holes even at a smaller width.
* **Low confidence on city performance.** The 15 pairs are a shortlist. Other shaders may also qualify. Different PSOs, masked variants and dynamic work can share labels. The name screen measures a share of sampled, named graphics draw stretches. It cannot prove a particular variant ran, how many meshlets it processed, actual padding, pixel cost or critical-path savings.

Independent reviews reproduced the width counterexample, compared output traces through the two changes, validated the admission controls, challenged lane ownership and masks, and checked real pipeline label construction. Additional negative checks cover count bits, reader layout and synthetic mask-only pixel labels. Visual equivalence remains untested.

## Start with completed logs

Run from the root. `screen.py` reads a completed drive folder with `profile.txt` or launcher settings, `tp-log.txt`, `done.txt` and a single matching engine log. It uses the target drive reader for metadata and lap boundaries. It accepts a stock native sampled log with `JAXE_CARD_TIMES` absent or `sample` and plain labels. Keep Tracy and `JAXE_SHADER_NAMES` off. Full card reports (`1`), third-party summaries, custom top lists and scoring CSVs have different formats. Missing evidence is unknown. A valid screen does not certify a clean or comparable run.

```sh
python3 -B -m unittest discover -s reports/mesh_exact -v
python3 -B reports/mesh_exact/screen.py /path/to/drive city
python3 -B reports/mesh_exact/screen.py /path/to/drive quiet
python3 -B reports/mesh_exact/screen.py /path/to/short-city city --short
```

The path must match the full 20 m/s drive or the corresponding [#46](https://github.com/sak0a/BUNT/pull/46) diagnostic. The full cores are 30–60 s and 150–180 s, the short cores 5–35 s. Times refer to reports of **landed** lists. There can be GPU lag across boundaries. The script requires at least four report boundaries spanning at least 14 s inside the core. It drops the first partial bucket, rejects gaps outside 3.5–7 s and shows the remaining boundaries. Confirm source identity, switch values, focus, camera, coverage and timestamps independently. Exclude stalls and changing configurations. Never score a short route as a full lap.

**Stock.** `pair_share_pct` gives lower and upper percentages of summed sampled `queue=0 draw` milliseconds. The lower bound includes visible matching names with 0.0005 ms rounding allowance. A remaining hidden name can be at most the last visible time plus the rounding allowance on a full ten-entry list. The total minus known other draw time caps the upper bound. These are bounds within recorded names, with no sampling confidence interval. Stock cannot establish zero lost marks or detect every missing report. Out-of-window malformed stock rows can also invalidate a file.

**Optional diagnostic.** If censoring is too wide, generate an external patch and apply it only to a disposable tree at the same base. Verify the SHA-256 of the LF patch is `7ba83b16b63e367f9052970c1fc0fc25505d3d29459e64252941552b34d00914`.

```sh
python3 -B reports/mesh_exact/probe.py /outside/new/coverage.patch
git -C /path/to/disposable apply --check /outside/new/coverage.patch
git -C /path/to/disposable apply /outside/new/coverage.patch
```

In that diagnostic build set `JAXE_CARD_TIMES=sample` with Tracy off. This adds a scan of existing aggregated names before truncation and one line per report. No new GPU queries, per-draw logging or GPU-to-CPU readback. The reference pairs come from [amd_lod.rs](../../crates/jaxe-shader/tests/amd_lod.rs). Bare `draws` marks without stage names are outside the existing draw bucket. Stretch time can include clears, transfers and waits until the next mark. Do not sum compute and graphics times.

`mesh-count-screen-v1` records sequence, graphics Hz, lost marks, total named draw ticks, pair ticks, other mesh, vertex and unknown ticks. The same reader checks sequence, reconciles bin totals, rejects an unknown bin or a changing clock in retained data and checks reported losses including the left boundary. Losses are counted across queues during recording and can precede landing. Zero reported loss cannot establish completeness. The enhanced range collapses to a point only for recorded labels. Neither format supplies a reliable per-frame denominator. Never divide the sampled total by presents or by the sampling stride.

The reader passed synthetic log and Rust consumer tests. The Rust test feeds real `add_stretches` and the generated classifier, including repeated marks below the top ten. The generated patch passed `git apply --check` and a Linux-hosted Rust-only MSVC-target check with GPU tests, bench and diagnostics. In scratch only the Windows C++ build step was omitted after the missing `d3d12.h` error. The log reader has not been run on a live Windows capture.

## Preflight the actual programs offline

Before any gameplay comparison, associate private listings with the actual bound PSOs, compiler options and cache generation. Include direct, indirect, masked and unmasked draws. Run `dxc -dumpbin` on trusted private mesh containers and pass the text listings in a known order.

```sh
python3 -B reports/mesh_exact/width.py first.ll second.ll
```

The reader follows `!dx.entryPoints` and tag 9 mesh state for the supported BUNT SM 6.6 format. It reports 1-based position, file digest, group size, declared maxima and output-count operands. Exit 2 means an unknown, malformed or unsupported listing, 1 means a dynamic primitive capacity above lane count, 0 means no such width signal. A dynamic operand uses an SSA name and may still hold a constant. Treat unknown or flagged variants as ineligible until reviewed. The reader recognized 108 main and six wide synthetic listings, flagging all three wide dynamic cases.

**No green light from width alone.** Prove one initialized request per group, every declared vertex and primitive slot initialized on each execution path, and equivalent topology and visible attributes. Keep fixed fallback wherever proof is missing. Require independent checks of motion, occlusion, alpha cutouts, LOD transitions, stationary bridge shadows and device health. The launcher AMD workaround also changes `JAXE_HEAP_FIRST_LANE`. Freeze heap policy and compare only `JAXE_MESH_COUNTS` absent versus `exact` in the same binary. A literal zero changes the recorded translator identity. Train both cache populations separately. Do not combine with other shader prototypes or preload switches.

## Decision rule

Use the baseline mean marked draw time D in ms per sampled frame, the **time share of truly affected draws** f and the matched fractional reduction r in those draws. The direct saving is D × f × r before overlap or displacement. A 10% reduction on half of six milliseconds would save 0.30 ms. This is illustrative. A slowdown is possible. No number of PSOs, removed static instructions or ratio of requested primitives determines r.

Use 0.30 ms of city draw time as an exploratory minimum, fixed before testing. If measured eligible time is smaller than the target, even eliminating that work cannot meet it directly. A small 15-pair screen alone cannot rule out other programs. A diagnostic A/B checks activation, output counts, the affected draws, all marked draws, graphics time and presents. Stop on artifacts, safety failures, stalls, unexplained misses or increased tails. Only continue with clean matched full, quiet and fast workloads and two balanced blocks per scored condition under the [performance protocol](../../.agents/skills/jaxe-performance/references/protocol.md). Require both blocks to beat control spread, independent end-to-end benefit, stable memory, first-use tests and visual parity. For rollback discard scratch builds and restart with the original binary and cache snapshot.
