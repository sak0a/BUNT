# Which mesh programs were observed?

This private, offline check reads one existing BUNT pass recorder `index.txt`. It reports execution records for the tree and water shader pairs in [amd_lod.rs](../../../crates/jaxe-shader/tests/amd_lod.rs#L7), keeping the alternate water cutout separate. It never opens a payload file. Keep the input and result private.

Run from the checkout root with Python 3.10 or newer.

```sh
python3 -B -m unittest discover -s reports/native_keys/reach -v
python3 -B reports/native_keys/reach/reach.py "$INDEX"
python3 -B reports/native_keys/reach/reach.py "$INDEX" --frames "$FIRST" "$LAST"
```

By default every frame header in one index is included, with missing interior headers reported. An explicit range includes both ends and requires every header. Use it for a city sample only with independent evidence identifying those **submission-frame labels in this same capture**. The index has no route position. Do not infer a city interval from another launch, a timestamp summary or the recording-frame label. Never add overlapping ring saves.

## What the counters mean

- [Program selection](../../../crates/jaxe-gpu/src/passrec.rs#L204) watches a prefix of any shader. We match both stage IDs in full as logged, using the [host stage order](../../../crates/jaxe-gpu/src/pipeline/host.rs#L835). Unwatched pairs report only `watched=false`. Zero for a watched pair means no matching row in the selected headers. The mesh-record denominator covers only observed watched programs, including unrelated meshes.
- The [recorder](../../../crates/jaxe-gpu/src/passrec.rs#L661) keeps details for a limited number of commands. [Submission processing](../../../crates/jaxe-gpu/src/passrec.rs#L1180) labels pending entries with the current present counter plus one. It stores each either as a full execution or in an **additional** count by program. `records` adds both. A count-only row lacks command type and dimensions. Repeated uses of the same pair count independently. Submitted-list processing cannot prove GPU completion or complete capture.
- [Direct mesh](../../../crates/jaxe-gpu/src/draw.rs#L7152) records `mesh X` around the native command after limiting X to 65,535. The direct sum covers only detailed requests. X can be zero. [Indirect kind 10](../../../crates/jaxe-gpu/src/draw.rs#L9968) reports the maximum record count for a call. Its sum bounds command records only for these detailed calls. Neither the actual count buffer nor group dimensions appear in the index. Emulation can [return before recording](../../../crates/jaxe-gpu/src/draw.rs#L9659).
- [The recorded pipeline](../../../crates/jaxe-gpu/src/draw.rs#L5999) identifies the original program pair. A specific masked variant, pipeline state, visibility, group eligibility, useful swaps and savings remain unknown.

The reader accepts the [703aff4 index layout](../../../crates/jaxe-gpu/src/passrec.rs#L1816) for a ring save or continuous recording. It rejects duplicate frames, execution IDs, submission positions and repeated per-frame program summaries. It checks selected mesh command shapes throughout the input. Payload descriptions and unrelated command details are opaque. Limits are 64 MiB, 500,000 lines and 65,536 characters per line. A clean cut between records is indistinguishable from a shorter index. Eight synthetic tests include the actual writer's format strings. No private capture was tested.

## Optional static screen

Combine a trusted cache from the matching profile and an existing capture to bound **observed records** for the two original pairs. Run in a private folder with a new output directory.

```sh
out=$(mktemp -d)
python3 -B reports/native_keys/run.py "$out/proof" --cache "$PRIVATE_CACHE" > "$out/screen.log" &&
python3 -B reports/native_keys/reach/reach.py "$INDEX" --frames "$FIRST" "$LAST" --screen "$out/screen.log"
```

The [translation profile](../README.md) must match. The reader requires the matching completion marker from the current runner. This input format cannot verify capture provenance or prove the active pipeline variant. The screen uses the mesh ID for the two original pairs and leaves alternate water separate. A structural rejection sets the ceiling to zero for that translation only. Otherwise the ceiling includes count-only records and excludes detailed calls with zero X or a zero indirect record limit. Missing input stays unknown and cannot exclude a record. Unwatched pairs get no numeric ceiling. `possible_records_at_most` applies only to recorded submissions under that profile. One indirect record in this table is a call that might issue many draws. Do not treat this as an estimate of GPU executions, city membership or savings.

## Why timing names cannot substitute

[Card zones](../../../crates/jaxe-gpu/src/cardzones.rs#L341) combine repeated keys into stretches and [sum by name](../../../crates/jaxe-gpu/src/cardzones.rs#L923). The [sampled report](../../../crates/jaxe-gpu/src/cardzones.rs#L1169) keeps ten names. The [ordinary report](../../../crates/jaxe-gpu/src/cardzones.rs#L1286) prints forty or all, with another list by last stage alone. Names, rounded stretches and last-stage rows cannot identify commands or recover omitted pair counts. These summaries are rejected as input.

## What would close the gap

A future diagnostic could label the actual bound variant after [pipeline selection](../../../crates/jaxe-gpu/src/draw.rs#L4247) and keep separate counters around [direct emission](../../../crates/jaxe-gpu/src/draw.rs#L7225) and [indirect emission](../../../crates/jaxe-gpu/src/draw.rs#L10084). Count effective groups and adjacent primitive candidates in the same group after final positions and valid indices are available. Preserve original slots. Reject any shared vertex under a common viewport because the two depth intervals touch. Separate invalid, unknown, tied and already ordered pairs. Only overlapping live samples with avoidable depth updates can establish an opportunity. This reader adds no runtime diagnostics.
