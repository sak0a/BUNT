# How much pixel shading could #36 avoid in a city capture?

The experiment keeps three questions separate.

1. **Was the pair present?** Match the captured mesh shader and its bound pixel shader to private DXIL. A mesh ID, indirect limit or timed stretch cannot answer this.
2. **Would the compiled candidate change these triangles?** Check the compiler result, captured draw state and actual per-group output. Count exchanges and projected bounding boxes separately.
3. **Did the GPU run the pixel shader fewer times?** Compare hardware pipeline statistics across unchanged and reordered replays of the same capture. Retain zero or negative answers. Samples passing the depth test, occlusion and invocation counts describe different work.

Only the offline logic has been validated. No real capture, target shader pair, D3D12 replay or counter measurement was available. The [Linux fixture](../README.md) shows why the distinction matters. In one synthetic distribution only 49 of 1,020 exchanges reduced any passing probe writes.

## Private workflow

Use an existing, trusted, locally owned D3D12 capture and a [private shader bundle](../capture/README.md#build-a-private-replay-bundle) from the same translation profile. Keep the capture, shaders and every report private outside the checkout. This tool opens a capture file in a separate qrenderdoc process. It never attaches to a game. It performs diagnostic reads of mesh output and optionally full target subresources. Use a dedicated replay host when available. Run separately from any timed benchmark.

Pick several city locations before looking at shader matches. Include quiet controls and preserve unsuccessful captures. Record build, route, speed, settings, driver, GPU, cache state and RenderDoc revision. Verify the **submission** frame and route distance independently for each capture. For 600 ≤ distance < 1,200 m supply a local label like the following, replacing the example values with evidence from that capture.

```json
{"capture_sha256":"<sha256 of the entire rdc file>","submission_frame":1234,"route_m":750.0}
```

The digest binds the label to exact bytes. It cannot verify the assertion about location. Omit the label for other or unknown locations. A report with `city: null` has no city attribution. Never infer identity by joining a separate recorder session, ordinal, workload name or duration.

Set `CAP`, `MANIFEST`, `RD`, `LABEL` and `PRIVATE` to local paths. Use a full path to a trusted qrenderdoc executable with Python support, a fresh output name in a private directory and one manifest at a time. Start with the unmodified census.

```sh
tool=reports/native_keys/replay/replay.py
python3 -B "$tool" "$CAP" "$MANIFEST" --qrenderdoc "$RD" \
  --city-label "$LABEL" --output "$PRIVATE/census.json"
```

The parent checks the capture digest before and after the child and uses exclusive output creation. It limits the child to 30 minutes. Use a new path on retry. Inspect errors locally. Missing observations, incomplete reports and timeouts are unknowns.

## Reading the census

- `mesh_events` counts leaf mesh dispatches. `unidentified_mesh_events` lacks readable mesh reflection. `rows` includes all events with the same mesh bytes, including those with a different pixel shader. `matched_events` counts only matching pixel variants. Match all DXBC bytes except the 16-byte validator digest. No guest-name fallback. No match can mean a different profile or different shader bytes.
- `geometry_observed` includes rejected shapes where MeshOut is readable. `geometry_only_with_swaps` is hypothetical for such shapes. `state_and_shape_candidates`, `candidates_with_swaps` and `candidates_with_box_overlap` are successively narrower screens among matches. Show each numerator over the matched denominator with missing observations and blockers. Blockers can overlap. A zero denominator is unknown.
- The [geometry reader](geometry.py) checks dimensions, topology, group sizes, offsets and rebased indices, then reads float4 clip positions at the start of each vertex. It applies the [exact #36 grid](../README.md#what-executes) within each group. It never pairs across boundaries. Repeated corners, unknown keys, sloped triangles and ties remain separate. Only strict LESS or GREATER gives a direction. Box overlap is a screen for possible interaction. It does not account for sample locations, viewport coverage, culling, clipping or earlier occlusion. Zero area uses host arithmetic.
- Refuse comparison unless every relevant dispatch has a ready compiler variant, a fixed position-only group, unambiguous event identity, the same source resource and depth direction, single-sample D32, ordinary writing depth, and compatible raster, blend, coverage and output state. Dynamic bias anywhere, unresolved bundles, absent structured metadata, shader ambiguity and possible command aliases block comparison. The [quad-mask pixel variant](../../../crates/jaxe-shader/src/emit/mod.rs#L1060-L1066) explicitly discards pixels and tests depth late. It remains countable but ineligible, as does a regular shader with a detected discard.
- Per census the tool limits attempted extraction to 65,536 groups and accepts at most 128 MiB of vertex and index data per event. RenderDoc can allocate and cache additional buffers before size checks. Repeated extraction, full-frame replay and output readback can consume substantial VRAM and RAM. These limits do not bound total memory. Stop on resource pressure.

## Optional counters on a compatible developer replay machine

**Both counter modes** use RenderDoc's D3D12 queries. The [reviewed version](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_counters.cpp#L654-L667) requests stable power state and reports device loss if Developer Mode support is missing. Only use these modes on an already configured, authorized hardware replay host. Skip them otherwise. Do not change machine settings or run beside a scored benchmark. Confirm known positive PS and occlusion controls and repeat unchanged captures before interpreting results.

```sh
python3 -B "$tool" "$CAP" "$MANIFEST" --qrenderdoc "$RD" \
  --city-label "$LABEL" --count --output "$PRIVATE/counts.json"
```

`--count` collects PS invocations and passing samples twice for matching events with distinct usable command offsets, even if the compiler rejected a shape. Confirm the counted and excluded denominators. Each event contributes once to a given subtotal. `ps_in_events_with_swaps` and `ps_in_events_with_box_overlap` are **all** baseline PS invocations in qualifying events. These two subtotals overlap. Neither measures savings. Multiple indirect records may share a command offset. Treat unknown or aliased counts as missing.

Before any substitution independently review the captured pipeline, the exact bound pixel DXIL, and all resources used by each affected event. Verify opaque replacement, no discard, material-dependent coverage, primitive identity, barycentric, derivative, helper-lane, wave, depth-output, side-effect, query, predication or cross-event ordering dependencies. Confirm static raster state and stable depth inputs. Empty reflection tables cannot exclude bindless writes. The [host uses directly indexed heaps](../../../crates/jaxe-gpu/src/pipeline/host.rs#L2163-L2171). If uncertain stop with the census. The acknowledgement records a human decision only.

```sh
python3 -B "$tool" "$CAP" "$MANIFEST" --qrenderdoc "$RD" \
  --city-label "$LABEL" --compare --reviewed-ps --output "$PRIVATE/comparison.json"
```

The [meter](meter.py) uses a temporary replay-wide resource substitution. An event selection alone cannot narrow its scope. It requires at least one predicted swap. It queries A1, B1, B2, A2 with A original and B compact. It removes the replacement between B runs to invalidate cached MeshOut, restores the original on error and frees the target. It rechecks shader membership, group layout, vertices, exact index order and byte digests of all bound color and depth subresources after each affected event. Mismatches fail the comparison. It rejects missing, duplicate, inconsistent or unconfirmed counters. The two A measurements must agree exactly and the two B measurements must agree exactly.

For a stable comparison, `ps_invocations_saved` is the sum of A1 minus B1 for those events. Its denominator is `original_ps_invocations`. A negative result means more invocations. `passed_samples_delta` is reported separately. Inspect the per-draw differences in `comparison.events` and all four runs, including losing draws. These are replay-specific observations. Instrumented MeshOut is a separate dispatch and cannot establish uninstrumented ordering. Equal target hashes do not prove material purity, all-frame visual parity or stability.

If candidates are rare or PS work does not fall, stop pursuing this rule for that workload. If savings repeat, evaluate the native ISA, occupancy, barrier stalls and absolute GPU time of the **whole affected pass** on an isolated future hardware branch. Compare independent matched route runs with all diagnostics removed, including frame-time tails, stability, full color, depth, motion and masks. Never scale the historical city timing by an instruction reduction, candidate fraction or replay counter change.

## Offline validation and API references

Run [the reproduction commands](../README.md#how-to-reproduce). [verify_native.py](verify_native.py) checks fresh dumps of 36 compiled mesh modules per arm against the geometry classifier. The compact, fused, folded and shared-word fixtures are separate controls. Only compact can be packaged by the private bundle workflow. For each synthetic arm 110,592 original tuples and 221,184 ordered tuple predictions agreed with the interpreter. Twelve two-group comparisons and twelve tie controls exercise the controller interface. The pixel shader, controller, targets and counters are test doubles. [test_meter.py](test_meter.py) also checks unavailable counters, regressions, restoration, color/depth differences, unknown states, changed dimensions, rebasing, invalid labels and command aliases.

The API assumptions come from RenderDoc revision `0fbee98867bedfbbbd3d451ffce58f7d9547fc34`. Recheck them when using a different build.

- [Position layout](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_postvs.cpp#L1430-L1468), [group compaction](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_postvs.cpp#L2634-L2704) and [MeshOut fields](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_postvs.cpp#L4154-L4169)
- [DXIL replay](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_replay.cpp#L3680-L3728), [counter aliases](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/renderdoc/driver/d3d12/d3d12_counters.cpp#L790-L822) and [qrenderdoc Python exit handling](https://github.com/baldurk/renderdoc/blob/0fbee98867bedfbbbd3d451ffce58f7d9547fc34/qrenderdoc/Code/qrenderdoc.cpp#L666-L724)
