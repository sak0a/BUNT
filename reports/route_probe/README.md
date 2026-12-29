# Find a city hitch in a completed drive

This offline tool answers two questions. Where did the longest present intervals occur in a named stretch of the original route? What did BUNT log around each one? It also creates shorter loops for later diagnosis. No launcher, input, engine, scoring, or capture setting changes. [#40](https://github.com/sak0a/BUNT/pull/40) stays separate.

Start from the repository root with Python 3.10+ and a new directory. See the [route and camera checks](ROUTES.md) for the optional Rust verification and later diagnostic setup.

```sh
work=$(mktemp -d)
p=reports/route_probe
python3 -B -m unittest discover -s "$p" -v
for zone in first-use city quiet; do
  python3 -B "$p/route.py" "$work/$zone" --preset "$zone"
  python3 -B "$p/verify_route.py" "$work/$zone"
  python3 -B "$p/window.py" "$work/$zone" "$completed_full_run" --full
done
python3 -B "$p/window.py" "$work/city" "$completed_short_city_run" --trace "$same_run_log"
```

Set `work` to your scratch directory and each run variable to a completed local run folder. The optional trace argument points to a plain text log from that same run. JSON goes to stdout. Keep logs, trace matches and run hashes private. For a custom selection use the distance arguments from the route guide instead of a preset. `--zone` changes only the display label.

## Three different questions from [#43](https://github.com/sak0a/BUNT/pull/43)

| Preset | Original metres | Full-lap seconds | Short-lap seconds | Planned loop including return |
|---|---:|---:|---:|---:|
| first-use | 240–320 | 12–16 | 12–16 | 42.000 s |
| city | 600–1200 | 30–60 | 5–35 | 69.085 s |
| quiet | 3000–3600 | 150–180 | 5–35 | 69.671 s |

The first loop starts at the original first point and retains the approach to 280 m. The city loop starts at 500 m and would miss that first-use event. The quiet loop provides a control for sustained work. All times assume the default 20 m/s. The full loop takes 234.931 s of movement. Keep boot, preparation, settlement, exit and log flushing separate. A 60 s hold still costs 60 s.

Prefer analyzing an existing full run first. A short drive changes prior streaming, cache and visibility history. Reconfirm the actual draws and pipeline activity. Do not assign a specific shader to a spike using its distance. [#43's summary CSV](https://github.com/sak0a/BUNT/blob/2306f6b48454c33296d41ede29f09c804b50ce7e/reports/windows/measured-runs.csv) has no per-present sequences. It cannot be used to reconstruct these windows.

## Input and output contract

- Generate a bundle from the pinned camera and drive sources. The reader reconstructs the bundle and checks route bytes and metadata. `--full` expects the original six-waypoint route. Otherwise the shortened route must match. The logged `fly` arguments bind the actual coordinates, speed, height, lap count and camera mode. `bundle_route` hashes the generated route even when selecting a region of the full loop.
- The run needs `done.txt`, `tp-log.txt` and one `perf*.csv` at the root or in `logs`. The tool reuses the repository's [lap checks](../../.agents/skills/jaxe-performance/scripts/compare.py#L100-L126). It requires the complete detached camera v2 settings line, one exact flight, a valid viewport sample and frame summary, and zero camera mismatches. Logs with missing or partial evidence cannot establish route windows. Inspect unmarked legacy logs separately with the comparison tool’s `--inspect` option when the required settings are available. It cannot authenticate two files taken from different overlapping runs. Keep an isolated output directory per process.
- The returned `route_blake3` must match the planned `camera-v2|<space-separated points>|6` bytes used by [benchfly.rs](../../crates/jaxe-hle/src/benchfly.rs#L590-L595). The full route and three short presets use precomputed Rust BLAKE3 values keyed by SHA-256 of those exact bytes. Other short routes need the optional Python `blake3` package or the check stops. A custom window within the stock full route still uses the full-route digest. Only the pinned detached camera v2 at 20 m/s and 6 m height is supported. A matching log and path do not independently verify the rendered image or game binary.
- [BUNT's clock](../../crates/jaxe-gpu/src/host.rs#L18754-L18773) feeds the same present intervals to the CSV and frame trace. [The CSV](../../crates/jaxe-gpu/src/perflog.rs#L230-L263) stores ordered integer microseconds for each row and samples wall time separately. The tool checks monotonic timestamps, counter resets, lap coverage, length sums and row maxima. It rejects a row mismatch above 125 ms and also bounds accumulated drift over the lap, allowing for truncation by less than one microsecond per present.
- The start time estimate works backwards from the row timestamp. The alternative forward estimate starts at the previous timestamp. Both ends of the interval under both anchors must be within the selected half-open range, plus a 2 ms margin for timestamp rounding. The margin cannot bound render or presentation delay. The JSON reports excluded boundary counts and their maximum, even for large spikes. It counts intervals over 1/60 s and overlapping *consecutive* 60-interval windows over one second. It never bridges an excluded interval. These are diagnostic counts under this edge rule, independent of the official scores.
- The five longest in-range intervals include up to two neighbors on either side, which may fall outside the core. `perf_row` counts CSV records starting at two. `interval_index` starts at zero within the row. `approx_lap_s` and `approx_source_m` refer to the estimated start. `row_telemetry` covers the whole row. A missing optional field or unavailable memory budget is null. A wait is not a measurement of GPU execution. Do not add overlapping counters.
- Optional [frame trace](../../crates/jaxe-gpu/src/frame_trace.rs#L179-L213) correlation requires a unique five-value match in both streams, consecutive frame IDs and no skipped records in that block. The candidate includes frame ID, preparation, queue wait, pipeline wait, shader misses, storage and residency signals. Repeated matches, missing neighbors, incomplete logs and gaps must never produce an inferred ID. The automatic trace can legitimately omit a hitch. Even a unique candidate needs independent verification. An ID from another run is unsuitable for triggering a precise capture.
- For a separate capture run use the manifest's fractional points or a spike's original distance. Compare neighboring rendered camera poses and actual events at that position. Record successful saves separately from requested captures. The analyzer schedules no captures and cannot determine whether a view was saved.

## Checks and promotion limits

On Linux all 14 tests passed. The same injected 120 ms spike was found at approximately 744.8 m in both simulated runs, with a matching trace candidate at frame 502. A 500 ms interval at the margin was reported separately. Tests also cover bad clocks, repeated small gaps, inconsistent maxima, mixed paths, damaged bundles, failed lap validation, missing telemetry, ambiguous traces, dropped records and ANSI-formatted UTF-16 logs. The Rust checker compared 321 first-use, 2,406 city and 2,406 quiet camera poses, with maximum position differences below 0.14 mm. An independent reviewer checked full-loop strings and the real 44-column header against the parser.

High confidence in the pinned geometry. Moderate confidence in diagnostic localization until checked with private raw logs. Low implementation cost and no recurring engine work. No live drive, wall-time reduction, frame-time gain, trace match or image quality has been verified on hardware. Use the existing [protocol](../../.agents/skills/jaxe-performance/references/protocol.md) for matched full-length runs, hardware verification and scoring.

[QFV](https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-gpu/src/bench/record.rs#L1006-L1008) keeps slow frames with segment-relative offsets. [Larp More Better](https://git.gtahub.st/larp-more-better/larp-more-better/src/commit/8e9044a022072158ce0f7ff0b7ecd2151727cf10/apps/larp/src/bench_route.rs#L8-L22) names zones and separates settling. These are design references. No peer throughput comparison was made.
