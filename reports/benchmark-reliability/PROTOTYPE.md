# BUNT benchmark reliability prototype (offline, synthetic)

Research prototype that accompanies [the report](README.md). It reads only the synthetic evidence it
generates. It never launches, measures, terminates or uploads anything, and it is not wired
into BUNT. Every figure it prints is synthetic and says nothing about real hardware.

```bash
python3 -B tests/test_proto.py
```

```bash
python3 -B run_demo.py
```

```bash
cd input-gate && cargo test --offline
```

| Path | What it is |
|---|---|
| `benchproto/metrics.py` | Exact formulas on raw per-frame intervals: FPS, nearest-rank percentiles, two named kinds of "low", time over 16.67 / 11.11 / 8.33 ms, hitch counts, tail support |
| `benchproto/sections.py` | Route windows in metres for fixed-time and fixed-step traversal, and a progress check |
| `benchproto/ownership.py` | Run id, process identity as (pid, creation time), scoped termination plan, completion and log selection |
| `benchproto/policy.py` | Verdict rules for both modes, the operator action table and the run's state machine |
| `benchproto/presentmon.py` | Cross-check of engine intervals against independent per-present records (PresentMon column names) |
| `benchproto/stats.py` | Run-level paired effects for ABBA, exact sign-flip test, Hodges-Lehmann, TOST equivalence and its sample size, the repository's screening limits |
| `benchproto/legacy.py` | What `release/bench-watch.ps1` computes at 703aff4, for comparison |
| `benchproto/synth.py` | Deterministic synthetic evidence for every scenario |
| `benchproto/pipeline.py`, `report.py`, `manifest.py` | One run from evidence to verdict, the example reports and the manifest check |
| `run-manifest.schema.json` | Minimal run manifest (JSON Schema) |
| `input-gate/` | Rust model of the scoped input policy at the game's input boundary, with tests |
| `examples/` | One example report per mode plus a validation pass, each marked synthetic |
| `TESTLOG.txt` | Output of the three commands above |
