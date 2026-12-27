# Cost of initializing private quad tags

This [#38](https://github.com/sak0a/BUNT/pull/38) companion brackets the work missing from the [raster experiment](../raster/README.md). It exercises five synthetic alternatives on a single-sample depth surface. The runner explicitly requires llvmpipe and Khronos synchronization validation. **Use these timings only to test the accounting.** A CPU rasterizer, concurrent cloud jobs, validation and serialization around timestamps make them unsuitable for predicting GPU costs or selecting a game path.

| Arm | Attachment for the edit | Initialize tags this epoch | Import and return depth |
|---|---|---|---|
| d32 | D32 | No | No |
| resident | D32S8 | No | No |
| seed | D32S8 | Yes | No |
| bridge | D32S8 | No | Yes |
| bridge_seed | D32S8 | Yes | Yes |

A resident replacement requires control of the surface lifetime. A bridge models temporary access to an existing D32 surface. The two formats cannot share a direct depth image copy in this experiment. Each direction passes through a device-local 32-bit buffer. No CPU readback is needed for either direction. A device-local pattern stores one byte per pixel, using the same four tags as the raster test. Its host upload happens once before trials.

All arms load depth, clear a rectangle through dynamic rendering and store depth. A private stencil attachment uses LOAD and STORE throughout. The edit makes a missing return copy visible. There is no mesh or pixel workload. A different depth pattern on every iteration, poisoned destinations and post-interval readback check every depth bit and every active stencil byte. Resident arms preserve tags across epochs. The first and last depth transitions of a bridge are included in its intervals. Uploads of initial depth, poisoning, validation readbacks, allocation, queue submission and waits are outside those intervals.

## Reproduce

Use the Linux Vulkan and compiler setup in the raster guide. This reuses the pinned device initialization, so the mesh-capable llvmpipe requirement still applies. No shader compiler is needed. Set `LVP_ICD` to the Lavapipe ICD manifest. From the repository root run

```sh
out=$(mktemp -d)
tool=reports/quad_depth/setup
python3 -B "$tool/run.py" "$out/odd" --icd "$LVP_ICD" --width 131 --height 73 --blocks 3
python3 -B "$tool/run.py" "$out/full" --icd "$LVP_ICD" --width 1920 --height 1080 --blocks 10
python3 -B "$tool/run.py" "$out/full" --check-only
python3 -B -m unittest discover -s "$tool" -v
```

Each block rotates the five-arm order and repeats it in reverse. Block zero is a retained warmup excluded from the summary. Each row in `ticks.csv` contains five 64-bit graphics timestamps. The four successive intervals measure depth import, stencil initialization, the rectangle edit and depth return. Empty phases keep the same timestamp boundaries and broad barriers. `limits.txt` records width, height, block count, timestamp period in ns, and the required allocation bytes for D32, D32S8, pattern and staging. All runs require a clean `validation.log`.

The parser reports each phase, the full interval and setup alone. For each observation setup is the sum of the three intervals excluding the edit. The arithmetic median and nearest-rank p95 of those sums appear in `summary.json` in ns. Its top-level timing fields select `bridge_seed`. Never sum component percentiles. No overhead subtraction is applied. The d32 and resident controls expose the cost of otherwise empty intervals. Check-only verifies the order, clock, plane counts and saved summary against the raw rows. Exact pixel comparison takes place in the live C++ run.

## Evidence and limits

The odd and 1080p runs passed 40 and 110 epochs respectively, including warmup. The latter compared 319,334,400 depth values and 182,476,800 stencil values across all arms. Three negative builds each omitted a single line from Trial::run in a scratch copy of setup.cpp. Omitting either moveDepth call failed the original-depth check. Omitting the conditional seed failed the stencil check. To reproduce, compile each copy with `g++ -std=c++17 -I"$out/full" setup.cpp -l:libvulkan.so.1 -o probe` and run `VK_DRIVER_FILES="$LVP_ICD" ./probe 19 17 2` in fresh scratch.

At 1920 × 1080 the software driver required 16,588,800 bytes for D32S8, 8,294,400 for staging and 2,073,600 for the pattern. Keeping the original D32 adds 26,956,800 bytes of other private resources for this particular bridge. Four full-size depth transfers and one tag transfer move 35,251,200 bytes of logical payload per bridge with a seed. Actual bus traffic depends on compression, tiling, cache and driver behavior. Resident reuse avoids the four depth transfers and amortizes the first tag upload. It still needs compatible views and valid tags after every clear, alias and resize.

For a real decision measure the same event window on the target API and hardware. Time each invalidation, actual tag refresh, import, return, transitions and restore, plus all PSO and depth-format costs. Compare against paired shading savings across the same retained draws. Verify complete pass time without diagnostic barriers or queries. Reject any changed later depth, stencil, color, motion or query results. The software run cannot establish those conditions.

## Paired draw experiment

[paired.py](paired.py) then combines real draws from the [synthetic #38 raster fixture](../raster/README.md) with all four tagged strategies above. Use the same DXC, Vulkan and SPIR-V tools as the raster study. Mesh shader queries are additionally required. In a disposable copy, the builder enables depth writes on the D32 baseline, retains the separate D32S8 format on tagged arms and enables mesh queries. The production renderer is untouched.

```sh
python3 -B reports/quad_depth/setup/paired.py "$out/pairs" --icd "$LVP_ICD"
python3 -B reports/quad_depth/setup/paired.py "$out/pairs" --check-only
```

[paired.cpp](paired.cpp) runs the ordinary entry discard on A and the stencil-only shader with a dynamic reference on B. Each draws the same 64 × 64 triangle under strict LESS, with 1, 4 or 16 partial masks in sequence. Tags are poisoned before each scheduled refresh. After the first three masks all covered pixels are at equal depth. Additional geometry is intentionally occluded. Check final RGBA against the A control and every depth, coverage and applicable stencil value against independent expectations.

For each of 12 comparisons, the initial A and B are instrumented. Check each dispatch in `events.csv` against its mask, 32 mesh invocations and the exact incremental passing samples. These counters detect a missing late draw even when final RGBA cannot. The 168 observations reported 19,468 fragment invocations per arm in aggregate on llvmpipe. Precise sample counts were identical per event. No avoided shading was demonstrated by this counter. The same results reproduced on a second run.

The next eight batches per comparison use no pipeline statistics or occlusion queries. The 24 ABBA blocks in `paired.json` retain the sign of each draw reduction, setup premium and net reduction in ns. The middle phase includes rendering and state changes. The other three phases include import, tag refresh and return as applicable. Measure each complete interval as well. The denominator is a whole batch. An apparent draw reduction can become a loss after setup. These software durations include barriers, CPU scheduling noise and tiny render targets. They test the instrument and cannot determine the best path on RDNA hardware.

Both runs matched all 120 batches each. Check-only recomputes from raw timestamps and counter rows. Live comparisons of individual texels run in C++ before the rows are published. To price a reviewed city window, follow the [capture and cost guide](../census/README.md) and collect target-device timings separately.
