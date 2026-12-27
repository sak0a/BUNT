# Which masked mesh draws can pay for private stencil?

Extends [#38](https://github.com/sak0a/BUNT/pull/38). **Offline only.** A survey can find the actual mask, baseline shading and event duration in an existing D3D12 capture. A separate review narrows that work to candidate epochs. An epoch is a contiguous run of draws allowed to share one private depth import and return. Only a paired experiment can determine whether it saves time.

No real city capture was available for development. The controller, counter and price examples in the tests are artificial. A missing capture, unrecognized pattern, missing counters or absent review gives an unknown result. The historical 1080p city P99 gap does not identify a shader cost.

## Private workflow

Use an authorized local capture, trusted qrenderdoc with Python support, and a trusted dxc. Work outside all checkouts in a private folder. No application attachment, resource substitution, cache write or gameplay configuration change is needed. The capture is replayed locally. Each distinct pixel program is disassembled in temporary private storage. Keep the report, disassembly, capture, labels, diagnostics and timing inputs private. The parent uses Python 3.10+ and a 30-minute subprocess timeout. A large capture can be expensive to replay.

Choose the frames first, including quiet controls. Record build, device, driver, settings, route, speed and cache identity independently. Supply a label file containing `{"capture_sha256":"<digest of RDC bytes>","submission_frame":1234,"route_m":750.0}` with real values for that submission. The digest binds the label to the file. The route evidence must come from the owner. City means 600 ≤ distance < 1,200 m. Omit the label for unknown location. Never join a new replay to an old report by frame number or shader name.

Set CAP, RD, DXC, LABEL and OUT to absolute paths. Start with state only.

```sh
tool=reports/quad_depth/census
python3 -B "$tool/replay.py" "$CAP" --qrenderdoc "$RD" --dxc "$DXC" \
  --label "$LABEL" --output "$OUT/state.json"
python3 -B "$tool/budget.py" "$OUT/state.json"
```

**Counter mode requires a prepared hardware replay host.** The [reviewed D3D12 counter implementation](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_counters.cpp#L654-L667) requests stable power state and can report device loss without Developer Mode support. Skip this step if the host is not already configured and authorized. Keep it separate from gameplay and all scored runs.

```sh
python3 -B "$tool/replay.py" "$CAP" --qrenderdoc "$RD" --dxc "$DXC" \
  --label "$LABEL" --output "$OUT/counts.json" --count
python3 -B "$tool/budget.py" "$OUT/counts.json"
```

- [pattern.py](pattern.py) traces the first discard through the translated SV_Position parity test back to the exact component of PS b0, space 0. [BUNT emits the predicate here](../../../crates/jaxe-shader/src/emit/shader.rs#L941-L972) and [binds the word here](../../../crates/jaxe-gpu/src/draw.rs#L4127). Only the actual bound PS and pixel-visible root constant count. An unmasked fallback cannot be identified as a requested quad draw from this evidence. Shader hashes use the [#37](https://github.com/sak0a/BUNT/pull/37) bundle convention of ignoring only the validator digest. No external shader inventory is required. Compiler rewrites, stripped metadata and unsupported profiles can produce false negatives.
- [census.py](census.py) visits all leaf mesh dispatches. The subsets are nested. `mesh` counts those events, `partial` requires a recognized 1–14 mask, `screened` additionally checks PSO and shader restrictions, and `reviewed` requires explicit evidence below. Blockers overlap. `masks` includes blocked partial masks. None establishes the cost of all city rendering.
- Each subtotal reports counted and missing events. Two unchanged queries must have equal PS invocations and passing samples, finite positive durations and at least one positive control in the cohort. Aliased file offsets, missing channels, zero-time events and unstable repeats are excluded with their denominator retained. Check both raw runs. Zero samples do not imply zero invocations. `event_sums_ns` are sums of complete replay-event durations in the two runs. They include geometry and timing effects. Do not equate them to pixel time, frame critical path, avoidable work or an FPS gain.
- This experiment is restricted to opaque, single-sample full-rate mesh rendering with strict writable depth and an isolated D32 surface. It excludes read-only depth, guest stencil, active predication, unresolved bundles, rate overrides, observed extra kills and known unsafe side effects. Reflection cannot prove the absence of heap writes, helper dependencies or additional coverage behavior.

## Review and estimate break-even

Use the exact SHA-256 printed for the counts report. Manually verify the actual bound shader pair, guest DB_SHADER_CONTROL bit 12, output flags and [all #38 safety conditions](../README.md#decision-and-remaining-risks) for **each** included event. Check command list, aliasing, residency, resource transitions, clears, unrelated readers, open queries, stable tags, material cuts, shader derivatives and full guest state restoration. A gap in leaf actions or a depth change forces a split. Contiguous ordinals alone cannot establish that reuse is safe. Treat unresolved boundaries as separate epochs or exclude the events. If `verify_dynamic_bias` is set, also require `"dynamic_bias_absent":true` after checking the effective bias at each draw.

Example review shape, with illustrative IDs only. Omit any epoch with an unresolved requirement.

```json
{
  "capture_sha256": "<capture digest>",
  "report_sha256": "<counts.json digest>",
  "epochs": [{
    "events": [410, 413],
    "proofs": {
      "guest_early_proved": true,
      "ordinary_opaque": true,
      "query_and_predicate_free": true,
      "no_other_kill_or_side_effect": true,
      "helper_and_derivatives_safe": true,
      "private_depth_roundtrip_safe": true,
      "uninterrupted_range": true
    }
  }]
}
```

```sh
python3 -B "$tool/budget.py" "$OUT/counts.json" --review "$OUT/review.json"
python3 -B "$tool/budget.py" "$OUT/counts.json" --review "$OUT/review.json" \
  --scenario "$OUT/scenario.json"
```

For sensitivity only, a hypothetical cost input looks like `{"kind":"assumption","width":1920,"height":1080,"roundtrip_ns":8000,"state_ns":1000}`. These numbers are invented. The price must match the surface extent. Charge one round trip including seed, transitions and return per epoch or per draw. Charge one state cost including restoration per run of identical PSO, stencil test and reference. Divide by the observed event sum for each repeat. A fraction of 0.20 requires reducing the complete events by **more than 20%** to cover these charges alone. A fraction of one or more is infeasible in that additive model. A smaller fraction does not establish a win. The [software experiment](../setup/README.md) cannot supply prices for a D3D12 adapter.

## Import measured costs later

`--timestamps "$OUT/times.json"` replaces `--scenario`. A separate instrumented hardware build must produce the timings. The baseline survey has no B variant. The importer accepts a JSON object with `kind` equal to `private-quad-timestamps-v1`, the same `report_sha256`, exact `review_sha256` and an `epochs` list matching the review in order. Each epoch repeats `events` and includes eight `runs` in A B B A A B B A order. Each run supplies

- `arm` as A or B, `variant_bound` and `complete_span` as verified true.
- `relative_ns` as five strictly increasing integer timestamps on the same queue, beginning before import, then after import, after tag setup, after drawing and after return including restoration. Use identical boundaries on A, with empty phases retained. Keep waits, transitions, state and PSO costs within the range. Reject ambiguous clocks, queue overlap or omitted work.
- `context_sha256` of the fixed input, configuration, device and driver record, and `parity_sha256` of independently verified per-event guest color, depth, stencil, motion, mask, query and subsequent output records. Both digests must match across all runs. The tool cannot authenticate operator evidence, distinct repetitions or physical provenance.

[intervals.py](../setup/intervals.py) computes mean A draw time minus mean B draw time, minus B's incremental setup time. It checks each four-run block independently. Negative values mean a loss. Reject any visual mismatch, incomplete run or stability fault. Two positive blocks justify a separate uninstrumented full-pass test only. Check city, quiet and streaming routes, memory pressure and frame tails before any adoption.

## Cloud checks

Run the following after [generating the #38 fixture](../README.md#reproduce-in-linux-scratch-space). The first command uses a controller double. The second runs actual dxc over 36 synthetic native modules, checks 576 mask routes on a controller double and rejects 48 altered disassembly controls.

```sh
python3 -B -m unittest discover -s reports/quad_depth/census -v
python3 -B reports/quad_depth/census/verify_native.py "$out/native"
```
