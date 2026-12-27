# Typed mesh lookup and raw view reuse

**Prioritize a cheaper experiment first.** Split the packed host constant into a slot and element origin before binding. Preserve the existing typed descriptor, first-lane broadcast, branch and dependent read. That avoids the extra lifetime and conversion promises required by raw aliasing. This is a new CPU model and synthetic HLSL study against BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`. No D3D12 dispatch, real draw eligibility, captures, CPU timing or frame-time change has been measured.

## Translation and host constraints

The shared expression is `slot = word & 1023` and `element = ((word >> 6) & 0x1ffff0) + (GroupID.x & 0x1ffffff)`. Verification of the 14 reported matches still requires the root index and correspondence with the actual metadata for each shader. The synthetic companion guest has CBuffer row zero channel one. Never assume that index for a different shader.

* `crates/jaxe-shader/src/emit/lower.rs` lines 5542–5580 track guest user words through `UserData`, including spill relocation. Lines 12183–12268 distinguish direct heap addressing from a table through t252. `shader.rs` lines 799–880 handle final clamping and nonuniformity. The typed path around lower.rs:16732 uses properties (10,1033) across many formats. They do not prove a 16-byte element, storage identity or FP bit behavior. The Radeon t255 raw-load guard at 16659 cannot be applied mechanically to the unmodified typed slot.
* `crates/jaxe-gpu/src/draw.rs` lines 4070–4100 and 4676–4728 resolve host data words and send the final constants. A follow-up should match a proven constant-root read at translation, reserve legal translated user-data positions and compute two derived values from the same **final** word there. Keep the original if any old user needs it. Preserve all original heap clamps, use metadata, heap sweeps, descriptor flags and root-state invalidation. Do not steal padding. Check 64-DWORD root budget, spills, indirect updates, overrides, persisted cache keys and PSO identity. Initially exclude indirect or late root mutations, untracked data, tables, insufficient space, mismatched shaders and unsupported profiles. Measure the extra CPU work and root traffic. No in-place rewriting of guest data.
* `descriptor/host.rs` lines 175–218, 1525 and 2234 track bytes per element and ordering. The mapped t255 stride and t253 shift tables are 2^21 dwords each, 8 MiB each. Equal strides can represent unrelated typed formats, structured buffers or a different resource. Neither table proves identity. A new full-sized alias table would cost at least another 8 MiB per heap at one dword per slot. The predecoded variants here use existing heap paths and hypothetical root constants instead.
* At `buffer_srv_on` (3168–3319) follow typeless normalization, grid substitution, count clipping, component mapping and rejection. Record the **selected** host resource, final offset, actual format, length and whether a null replaced the view. `byteviews.rs:srv` can quietly substitute null on refusal and returns unit. A nonempty `kept` slot or the caller's success cannot prove the binding. Carry an explicit creation outcome. Do not touch the live heap to survey it.
* One raw route is reuse of an already valid, immutable exact raw window. `HostHeap::raw_at` (1807) shows the required alignment and keep policy. Prove a separate dynamic lease, excluding reserved heap view, loop, lighting and mesh slots (617–664), and retain it through queue completion before release (1634). A new per-draw view would itself cost CPU time. The other route is the fixed fed view at `view_title_limit() + 1` (1225). Existing `fed_bytes` (3132) rejects typed views. Table reuse through `draw.rs:10436` refreshes the source and only proves the range belongs to the wider heap. The wider view does not preserve the original typed end. Both routes require positive evidence of an identical physical snapshot, update order, resource state, read ownership, no writes or alias hazards and stable lifetime. The per-frame heap sweep at draw.rs:5161 explicitly allows stale data. Do not equate guest addresses with identical host backing.

## Offline evidence

`check.py` extracts the pure range and DXGI-size functions from #64. The CPU model checks both raw routes, rejecting unknowns. It assumes complete nonwrapping write epochs and positive attestations through completion. These inputs are synthetic, not capabilities currently available from BUNT. An after-the-fact observation can classify a past run only. A deployment needs a proven lifetime contract before submission. The screen only accepts normalized R32, RG32, RGB32 and RGBA32 float views with a separate component-zero bit-preservation guarantee. In particular no NaN or denormal behavior can be inferred from this survey. It enforces alignment, positive final creation, a conservative upper limit, same backing, no writer, and every direct X group within the clipped extent.

The test exhausts all 134,217,728 low 27-bit packed fields with high bits set. Across 98,560 range cases there were 8,000 accepted, 121,536 identical dword addresses including both predecoded variants, and 237 rejected mutations. The model rejected 41,280 aligned cases for typed bounds. One explicit counterexample places a raw read at exactly the first byte after the typed view, still inside the raw heap. These are deliberately weighted controls and give no city prevalence.

`route.hlsl` models a guarded first component and dependent low-16 load. All 22 DXV-accepted DXIL programs retained one broadcast and two fetches. All use the same synthetic five-word cbuffer including unused fields, so no additional root cost is represented. `shaders.py` compiled 264 validated RADV null pipelines with unchanged partner pixel bytes. Two mappings of raw descriptors (storage buffer or texel), three AMD targets and two host waves were checked. Each alias row includes 4, 8, 12 and 16 byte strides. Deltas are candidate minus typed baseline, in static machine instructions, from this analogue only.

| Variant | Storage buffer | Texel |
| --- | ---: | ---: |
| typed_fold, CPU split only | −4 to −3 | −8 to −3 |
| exact, raw slot | −5 to −2 | −4 to +2 |
| biased, raw slot and byte offset | −5 to −1 | −2 to +3 |
| fed, fixed raw slot and offset | −6 to −2 | −3 to +2 |
| fed_fold, fixed slot and CPU-adjusted first byte | −9 to −5 | −6 to 0 |
| exact_fold, raw slot and CPU-adjusted first byte | −8 to −4 | −5 to +1 |

Typed CPU splitting reduced DXIL by two statements (47 to 45) and saved instructions in all 12 target configurations. Raw access did not always help. No tested comparison changed allocated VGPRs, SGPRs, LDS or scratch. Runtime value is uncertain. This analogue has different root layout, no live heap clamps, no real binding guarantees, and different instruction scheduling from the BUNT emitter. For MODE 5 (`typed_fold`) the synthetic `alias_slot` carries the original typed slot and `byte_bias` carries the **element** origin. MODE 4 and 6 instead use byte offsets. The fixed raw slot 513 is a synthetic limit of 512 plus one, never a hard-coded engine value. CPU address examples use independent larger slot counts and do not supply runtime inputs to the compiler check.

## Reproduce

Run the CPU check with Rust and Python 3. The second check needs the companion RADV probe kit built in separate scratch, including its probe.py, probe, convert, cb/ and control.spv. Use DXC 1.10.2611.19, DXV, SPIRV-Tools and Mesa RADV 25.0.7 with validation. The harness forces null hardware for compilation and never draws. Keep output files in fresh scratch.

```sh
python3 -B check.py "$SOURCE64" > "$WORK/expected.txt"
cmp expected.txt "$WORK/expected.txt"
python3 -B shaders.py "$BUILT_RADV_KIT" "$RADEON_ICD_JSON" > "$WORK/compilers.csv"
python3 -B summarize.py "$WORK/compilers.csv" > "$WORK/summary.txt"
cmp summary.txt "$WORK/summary.txt"
cmp compilers.csv "$WORK/compilers.csv"
```

For a future unscored device survey, count recognized sites, actual branch draws, unknown dimensions, validated split opportunities, normalized formats, successful existing exact or fixed aliases and rejection reasons. Avoid exporting addresses and raw data. Only then consider a native emitter opt-in, with independently isolated caches, complete PSO and DXV checks, color/depth/geometry comparison, and warmed matched city and quiet controls. Keep the original default throughout.
