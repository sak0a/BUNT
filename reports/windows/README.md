# BUNT native Windows testing · Independent review brief

Review checkpoint 1 · 27 December 2026 · Measurements through 00:19 UTC, with follow-up notes

**Hold all performance promotions.** The automated native 1080p route with RT averages above 60 FPS on this machine. It still drops below the target in the city. Both full historical comparisons had average FPS deltas inside the control spread and failed clean-warm eligibility. No candidate has shown a qualified FPS or tail improvement. No merge, setting change or release has been made.

## Start here for independent review

- [32 measured drives](measured-runs.csv) include build and cache identities, frame times, memory, waits, hitches and work exclusions. [Coverage of PRs 1–28](pr-coverage.csv) records the original heads and separate findings. The [preload experiment](preload.md) includes the complete diff as text and its open questions.
- Recompute the medians, control ranges and block directions before prioritizing changes. Then rank the next three tests. For each, give an alternative explanation, the smallest measurement that could distinguish it and a stop rule. Consider sustained city cost and first-use stutter separately. Assess the two stalls independently of speed.
- The [performance protocol](../../.agents/skills/jaxe-performance/references/protocol.md) applies. This snapshot supports an offline review. The live test owner controls the machine. Private captures, game files and user data are excluded.

## Workload and confidence

- [BUNT](https://github.com/sak0a/BUNT) main `703aff4925589195a9a1145e29b9709be2002028`. Historical `ea616edb5ce8159b25ef49859bce68cf57e6114b`. Upstream revision checked `6ffc043e932a110f4c97628dc3c54a23334c084a`. No upstream code imported.
- Windows 11 Pro 26H2 build 26300.10251, Ryzen 7 9800X3D, RX 9070 XT, driver 32.0.32031.5009, 32 GiB DDR5-6000. PCIe 5 ×16 and a 16 GiB BAR. HAGS enabled. 1080p 60 Hz monitor.
- Release, locked Rust dependencies, bench feature. Rust 1.98.1. Series X, RT at the title setting, native 1:1, aligned 1920×1072 → 1920×1080. No frame generation, no VSync. A 4,698.6 m detached camera route at noon, 60 s hold, 20 m/s. Faster traversal at 50 m/s is a separate diagnostic. This does not reproduce free-driving input.
- Fixed order A1 B1 B2 A2 A3 B3 B4 A4. One fresh process per arm, common verified engine-cache snapshot within each set. Empty means an empty private engine cache. No driver or Windows cache purge. Median of four per-process scores per arm, complete bins after the 5 s trim. Lows are reciprocals of the mean of the longest 1% and 0.1% intervals. Do not mix series. Shader misses or sampled pipeline work reject clean-warm eligibility.
- 32 fork branches and 28 PR heads inventoried. All #6–25 screened. Some are research reports, models or non-executable experiments. The earlier portable recording microbenchmarks cannot predict game performance.

## The measured result

| Complete set | FPS A → B | Mean ms A → B | P99 ms A → B | P99.9 ms A → B | Main limitation |
|---|---:|---:|---:|---:|---|
| Historical → fork, first | 70.62 → 70.53 | 14.160 → 14.178 | 20.53 → 20.96 | 29.67 → 30.15 | New shader misses in 4 of 8 |
| Historical → fork, repeat | 69.40 → 69.35 | 14.410 → 14.420 | 21.28 → 20.84 | 30.51 → 30.43 | Two pending pipelines in historical A3 |
| Mask preload off → exact | 70.64 → 70.71 | 14.156 → 14.142 | 20.96 → 20.37 | 29.15 → 29.41 | One new shader miss in A4, opposite P99.9 block directions |
| Same mask switch, empty history | 70.21 → 70.21 | 14.244 → 14.243 | 22.98 → 23.37 | 44.30 → 44.58 | Negative control, zero preloads both sides, P99 worse by 0.39 ms |

Latest main-side repeat measured 41.20 / 29.50 FPS lows and 14.25 / 18.00 / 20.84 / 30.43 ms P50 / P95 / P99 / P99.9. Its average frame has 2.25 ms headroom at 60 FPS, but P99 is **4.18 ms over**. Mean gaps to 90 and 120 FPS are **3.31 and 6.09 ms**. P99 gaps are 9.73 and 12.51 ms. Historical FPS spread 0.110 vs a −0.050 FPS delta. The two block deltas were +0.0148 and −0.0705 FPS. In the first comparison P99 worsened by 0.433 ms against a 0.272 ms control range. With empty history the mask comparison showed a 0.392 ms increase in median P99 against a 0.227 ms range, with both blocks worse. Neither arm activated preloading there.

### Reading the evidence

All four sets returned checker exit 2, invalid for warm scoring. Each CSV row inherits its set result. The fourth set deliberately starts with empty history. Treat all four comparisons as observations. In CSV order the sets in the table are `scored/basew01`, `scored/basew03`, `scored/quads01` and `cold/qcold01`. For each set split rows by the first letter of `arm` and take the median of each metric. The A spread is max minus min across the four A runs. Within each four-run block subtract the mean of the two A scores from the mean of the two B scores.

- `h50`, `h100` and `h500` count intervals at least 50, 100 and 500 ms. `low1` and `low01` are in FPS. `p999_ms` is P99.9. `*_over60_pct` counts the share exceeding the 60 FPS frame budget. `*_under60_windows_pct` counts the share of overlapping 60-frame windows longer than one second.
- `telemetry_*` fields are per-frame weighted measurements over complete recording windows. `telemetry_dropped` includes work deliberately excluded by the renderer, such as a lens prepass. All 32 runs recorded zero `skips_other` in the checker. A zero there does not establish visual parity or perfect draw coverage.
- The CSV supports recomputation of the full-route summaries. Segment FPS, individual hitch attribution, hardware diagnostics and interrupted launches below are separate observations. They cannot be reconstructed from per-drive summaries alone.

### Segment and profile checks

City at 600–1,200 m averaged 62.75 FPS. **35.98%** of intervals exceeded 16.67 ms and 17.71% of overlapping 60-frame windows took over a second. At 3,000–3,600 m the corresponding results were 73.24 FPS, 0.55% and 0%. Native 1440p was 57.97 FPS in a pilot. The normal 1440p upscaled profile with the 60 FPS cap and generation disabled was 58.07 FPS in a separate pilot. Both are observations from individual runs.

## What appears to cost time

- **Graphics.** Native D3D12 marks accounted for 1,007 sampled frames per queue without drops. Graphics work averaged 12.610 ms, including 6.017 ms of compute dispatches, 5.111 ms of draws and 0.776 ms of barriers. Concurrent compute averaged 1.824 ms including 0.252 ms BLAS building, 0.080 ms refit and 0.179 ms TLAS building. Do not add queue totals. Across the route 977 of 1,007 marked graphics workloads alone exceeded 8.33 ms. Native 120 is far from demonstrated.
- **City.** Draws contributed 1.958 ms of the 2.051 ms city vs control difference. In a separate fast trace, 73.23% of city 60-frame windows exceeded one second. A masked-pipeline change alone will have difficulty fixing the sustained city deficit.
- **Queue activity.** One timing diagnostic observed about 98.29% estimated queue activity, 0.238 ms idle and 2.131 ms with work on both queues. Graphics waited on compute for 0.209 ms and compute waited on graphics for 11.427 ms, with substantial overlap. Queue activity is a fence estimate. Thread waits and CPU preparation also overlap.
- **Stutters.** One historical 556.33 ms frame had a 548.7 ms pipeline wait. One main 330.76 ms frame had a 316.4 ms wait. Other 50–90 ms hitches occurred with no recorded GPU or pipeline wait. The latest warm repeat had zero misses yet two pipeline jobs at 14.011 s. A separate interrupted comparison had two at 14.025 s on the other revision. In eight separate diagnostic launches two masked variants were first requested on the same frame near 280 m. Inline builds overlapped by 2.22–3.20 ms on controls. Both variants were ready in all four enabled traces. The uninstrumented samples contain no keys, so that association remains a hypothesis.
- **Limits.** No trustworthy physical PCIe byte rate or button-to-photon timing. The driver bandwidth field stayed at 4 in all 84 calibration samples, including idle. No PIX, GPUView, RGP or RMV available in the checked installation. PresentMon was cross-checked against engine intervals. Telemetry and diagnostics are separate from scoring. Verified RT configuration is insufficient to establish visual parity.

## Experiments and decisions

1. **Hold [#24](https://github.com/sak0a/BUNT/pull/24).** The specified ignored native test actually ran once and passed. Stronger isolated DX12 tests passed. A successful diagnostic recorded 94,569 groups. Two marked enabled launches then stalled before the route. A matched disabled control finished. On the second failure 9 of 22 groups were already past completed fences. The first blocked compute lists had no packed work, with one packed shader later. No observed wait cycle or confirmed TDR. No further enabled gameplay runs. Look for an isolated producer/consumer or list-progress discriminator. Do not blame an individual shader or call this a speedup.
2. **Memory.** [#21](https://github.com/sak0a/BUNT/pull/21) recorded no eligible forwarding conflicts or transferred bytes on the tested path. #18/#20 models do not establish gameplay savings. Allocation reuse helped all ten isolated cases in both orders. Single-read placement reversed with order. Multi-read 4 and 8 MiB component cases favored mapped local buffers. Real owner and reuse counts must justify any change.
3. **Storage [#11](https://github.com/sak0a/BUNT/pull/11).** File-backed reads, short reads, retry and sentinel checks passed. Real diagnostic lap requests were 9.345 GB historical and 9.391 GB candidate. The earlier build initialized every byte. #11 needed only 17.29 MB of zeroing and reused 99.816% of requested scratch. This concerns CPU initialization. Compare clean builds against its original parent and check queue ages, bytes, drops and tails.
4. **Shader preload.** The private opt-in `JAXE_QUAD_PREWARM=exact` intersects previously masked base keys with variants in the existing hot prefix. No default changes. In two diagnostic blocks, 0/706 vs 686/686 first-use requests found a ready variant. Median sum of per-frame maximum first-use waits fell from 351 ms per lap to zero, with the same direction for shared keys. No whole-draw fallback. Counts of waits over 5 ms varied by 30 across controls and failed the strict joint noise test. The measured mean frame time was 0.014 ms lower with the switch on, inside variation. Remaining checks include a second trace, uninstrumented rerun, busy/fast route and separate A/A/B motion and fidelity. Do not claim a gameplay win.
5. **Draw and shader research.** [#22](https://github.com/sak0a/BUNT/pull/22) had zero compatible consecutive direct indexed pairs in 17,635 nonempty draws across 224 selected frames. This does not cover mesh or indirect draws. #23 modeled regressions under stale predictions. #19 passed bounded D3D12 and Vulkan checks with an unresolved wave statistics discrepancy. All 67 selected compute programs were ready at first observed demand. Fifteen real mesh/material pairs passed offline dynamic-count checks and pipeline creation under both settings. Test the existing exact mesh count option next with both shader-key populations trained, unchanged RT and visual controls.
6. **Independent correctness.** Main lost two keys in a simulated failed save and missed two CPU writes in the native dirty-page test. #3 passed the save retry and #16 applied to main passed eleven mirror cases in both modes. Large eligible chunks were absent in the sampled gameplay path. These issues deserve separate correctness treatment.

## Reproduction and priorities

Build with `cargo build --locked --release -p jaxe --features bench`. See [#25](https://github.com/sak0a/BUNT/pull/25) for Windows evidence preparation. Compare with the target branch checker. Preserve every rejected series. The other historical warm attempt ended during B4. Three further mask attempts stopped for CPU activity, servicing or input. An additional historical empty-cache comparison stopped during the sixth launch before the drive. These attempts do not enter the four complete sets.

The strongest sustained-cost lead is the existing `JAXE_MESH_COUNTS=exact` option. Test absent versus exact in the same main binary after training both shader populations. Check dynamic counts in the shaders actually used and repeat separate image and motion controls. Follow up with #11 against its own parent and a controlled low-commit test for the preload path. A fast-traversal control remains necessary.

| Tested binary | SHA-256 |
|---|---|
| Historical | `7e8f665c617d7ae5e7c697e025fda4820b395421edfaa727062381c6ffbe87ad` |
| BUNT main | `fc2d04ec32a19d3f230a66b39188ab1397431a023e293b3ea902a5f8e47794bb` |
| #11 head 8a65be6dd3de78df5e2ede039cc252fe5eb6cac4 | `f67c04daac466c7436fb247d889cd2ec7dc19aac817864017cb84867481ad1e9` |
| Preload on BUNT main | `797cfab4913049241f0cc1015429e66f49db08c93e19deef792aab910b2a2097` |
| Preload source diff | `989ed079f41bfdfe728f478887cfd09e56eb61dc743a929068e30163057b737c` |

Full captures and logs remain private. This interim analysis is suitable for planning. It cannot certify a merge, release or change in defaults.
