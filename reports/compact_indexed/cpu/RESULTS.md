# CPU cost of indexed recording and synchronous replay

**Retain as opt-in.** In this packet-only benchmark the compact path pays slightly more to record each indexed draw and saves more on replay when every call is indexed. The sparse case has no resolved gain. The run did not measure a city frame, worker time, GPU time or the user's PC.

Both versions came from the pinned sources in `run.py`, compiled together with Rust 1.98.1 for Linux x86-64 on a cloud Intel Xeon Platinum 8370C vCPU. CPU affinity was 4. All four sets used identical executable bytes, SHA-256 `c3909c3b38c2648edda16638e303f78bbd670471ea5a9050d08ae25a6de59b72`. The host can vary independently of the workload. Reproduce the long and short runs with [the harness](README.md). Every run checked full replay arguments and physical and logical boundaries on 144 untimed examples, with fresh streams and retained capacities. Two separate mutations of signed offsets and logical boundary accounting failed the checks as expected.

## Main experiment and sensitivity check

Positive means less CPU time in the port's compact hook than in its plain hook. Values are median paired savings in **ns per recorded call**, including every non-indexed call. Brackets give block bootstrap 95% intervals. The long version times 32 successive streams per arm. Its pronounced variability in both treatment and A/A prompted two follow-up runs using single-stream arms and 17 independent quartets per time group. All observations are included.

| Indexed calls / 4,096 | Long 1 | Long 2 | Short 1 | Short 2 |
|---|---:|---:|---:|---:|
| 0 | +0.21 | −4.43 | −0.108 [−0.174, +0.091] | +0.088 [−0.012, +0.143] |
| 80 (1.95%) | +2.73 | +0.61 | +0.132 [−0.083, +0.237] | +0.019 [−0.032, +0.091] |
| 1,024 (25%) | −0.79 | +3.84 | +0.314 [−0.079, +0.563] | +0.307 [+0.164, +0.466] |
| 4,096 (100%) | +2.40 | −0.83 | +0.684 [+0.642, +0.758] | +0.645 [+0.516, +0.685] |

All eight long off→on intervals include zero. In the first long 100%-indexed set all treatment and control arms together ranged from 10.63 to 165.63 ns per call, with 11.74 and 42.52 ns at the 10th and 90th percentiles. The long 100% A/A controls alone showed +1.47 and +0.31 ns. A same-binary timing result can still be noisy.

On the short 100% indexed runs the off→on treatment was positive in 32 of 32 groups for each run. The independent raw quartet order checks showed +0.632 / +0.703 ns for ABBA / BAAB in run 1 and +0.617 / +0.579 in run 2. Short A/A effects at 100% were −0.064 and −0.006 ns. The three timing components were summarized independently.

| 100% indexed, ns per draw | Recording saved | Synchronous drain saved | Total saved |
|---|---:|---:|---:|
| Short 1 | −0.081 | +0.735 | +0.684 |
| Short 2 | −0.146 | +0.793 | +0.645 |

The timed stub computes an argument digest. It issues no GPU work. Buffer layout, CPU prefetch, call-target prediction, compiler code layout and the stub can all influence the measured effect. The short *stock* to compact comparison suggested 1.51 and 2.74 ns saved at 100% exposure, but it also suggested 0.66 and 2.09 ns at zero exposure. Stock to plain likewise changed by 0.70 and 2.18 ns at zero exposure. The original source and the port use independently compiled paths. Do not attribute those differences to packing.

## Magnitude and next check

At 10,000 indexed calls in a matching all-indexed workload the short-run treatment medians scale to **0.0065–0.0068 ms of synthetic CPU time**. This hypothetical batch saves exactly 160,000 bytes of recorded packet data but retains the original chunk cadence. No observed real draw count supports extrapolating that exposure to a city frame. In sparse streams, transforming noise to a per-indexed-draw estimate multiplies it by 51.2. Time removed from parallel replay might leave frame time unchanged. The producer's cost increase could matter when recording itself sets the pace.

Verify real eligible hook counts, payload bytes, and per-frame producer, replay, wait and GPU-overlap timing independently. Check the original build and both switch settings with actual list creation, table selection, workers and release before judging an FPS effect. Stop if the renderer skips the hook, stream order changes, the producer regresses materially, or the gain fails to exceed controls.
