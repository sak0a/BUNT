# Short city diagnostics

Use the short flight to investigate a specific stretch of the built-in drive. The compiler runs offline and writes two files. It never launches BUNT or changes the engine, launcher or benchmark scoring.

## Generate and verify

From the repository root, choose a new output directory outside the checkout. The compiler uses Python 3 standard libraries. The independent geometry check and the last unit test also use Rust with edition 2024 support.

```sh
python3 -B reports/route_probe/route.py /tmp/bunt-city
python3 -B reports/route_probe/verify_route.py /tmp/bunt-city
python3 -B -m unittest discover -s reports/route_probe -p test_route.py -v
```

For a shorter straight section with asymmetric margins, use another directory.

```sh
python3 -B reports/route_probe/route.py /tmp/bunt-straight --start-m 2050 --end-m 2300 --approach-m 40 --departure-m 60
python3 -B reports/route_probe/verify_route.py /tmp/bunt-straight
```

The distances follow the original 3D polyline, starting at its first waypoint. The core must fit in one source lap. Margins can cross its seam. The outbound path must remain shorter than the full lap. If a cut would almost duplicate a waypoint, adjust the corresponding margin.

* `route.txt` contains XYZ rows for the existing [street parser](../../crates/bunt-hle/src/benchfly.rs#L452-L478). BUNT closes the loop automatically. On a straight cut the compiler includes a midpoint to meet the parser's three-point minimum.
* `manifest.json` binds source hashes, route bytes, expected fly arguments, distances and planned times. `core_start_s` and `core_end_s` are seconds since the first lap marker in `tp-log.txt`. A `capture_points` entry suggests a position within the core, its original distance and the corresponding short-lap time. No capture is scheduled.

## What the default saves on paper

At 20 m/s the original 4,698.616 m lap takes **234.931 s of planned movement**. The cut traverses source metres 500–1300 in 40 s, then returns directly for 581.695 m in 29.085 s. That makes **69.085 s of planned movement**. Neither figure includes boot, shader preparation, settling or the final telemetry flush. These are geometry calculations. End-to-end test duration and FPS are unmeasured.

| Selection | Source distance | Short-lap offset |
| --- | --- | --- |
| Core, end excluded | 600–1200 m | 5–35 s |
| Suggested quarter, half and three-quarter views | 750, 900, 1050 m | 12.5, 20, 27.5 s |

Use only the core for diagnosis. The 100 m approach and departure protect the camera heading near the cuts. The [detached camera](../../crates/bunt-hle/src/benchfly/camera.rs#L33-L57) computes a chord through positions up to 12 m either side. At least 13 m on each side and a 192 m closed lap preserve that sampling span. The return shortcut may pass through scenery. Starting farther along the route changes streaming, traffic and cache history.

## Evidence and limits

`verify_route.py` checks the bundle and compiles the pinned [drive](../../crates/bunt-hle/src/benchfly.rs) and [camera](../../crates/bunt-hle/src/benchfly/camera.rs) geometry functions from BUNT `e4760b791c2c916be1f56b1ad64168742addd033` in a temporary directory. It checks the Rust street parser, formatted coordinates, closed-lap distance, and detached poses at intervals of at most 0.25 m plus turn samples. Source changes fail closed. Review the parser, speed, height, timing and camera policy before refreshing pins.

That file is upstream `6b96ab05beba935d8ead2627040c7a648c9d3afa` plus the coverage recorder's call, which only a `city-screen` build has. Since the pin before it upstream lets F10 queue a route of the player's own, read by the same street parser. The route constant, the camera file and every geometry function are unchanged. The pin before the sync was BUNT `703aff4925589195a9a1145e29b9709be2002028`. The review for the new one found the same waypoints, the same default poses and the same digest input. A bundle made with the earlier pin names it in `manifest.json` and is refused. Generate it again, `route.txt` keeps the same bytes. **The scene around the route changed**, see [Compare laps from before and after the upstream sync](README.md#compare-laps-from-before-and-after-the-upstream-sync).

The default Linux check compared 2,406 samples and found a maximum position difference of 0.0001365 m and a maximum axis-vector difference of 0.0000062. This validates camera math only. The game, driver, rendered images and actual timing still require separate testing.

For a later isolated diagnostic, use the existing [CLI fixture protocol](../../.agents/skills/bunt-performance/references/protocol.md) with one lap, perf logging, unique outputs and the following effective settings for just that run.

| Variable | Value |
| --- | --- |
| `BUNT_STREET_ROUTE` | Absolute path to the generated `route.txt` |
| `BUNT_DRIVE_CAMERA` | `1` for the detached camera |
| `BUNT_DRIVE_SPEED` | `20` |
| `BUNT_DRIVE_UP` | `6` to preserve the built-in height. Street routes otherwise default to 1.5 m. |
| `BUNT_DRIVE_STEP` | Unset to retain real-time motion |

Keep the same settle period and prepared fixture for both arms. Check the actual fly arguments, completed lap and viewport validation. Keep the perf CSV row after lap end. Use separate capture runs and compare the tagged draws and views at corresponding source distances against a full drive. Presentation delay and scheduling can shift the observed frame. A short diagnostic cannot establish sustained speed, tail performance or visual parity.

The segment-relative capture suggestions follow [QFV's capture fractions](https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-gpu/src/bench.rs#L639-L715). [Larp More Better's named zones](https://git.gtahub.st/larp-more-better/larp-more-better/src/commit/8e9044a022072158ce0f7ff0b7ecd2151727cf10/apps/larp/src/bench_route.rs#L8-L22) also separate settling and camera traversal. BUNT already supports real-time and fixed-distance movement. The probe selects real time to correlate with the perf log.
