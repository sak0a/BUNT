# Private mesh command records and replay shaders

Use [export.py](export.py) to count recorded mesh commands in one continuous pass recorder session. Use [bundle.py](../bundle.py) independently to translate an owned shader cache for [capture replay](../replay/README.md).

**The pass index and RenderDoc event stream cannot be joined.** A program pair can recur many times. No pass recorder ID, list position, frame label or ordinal identifies a RenderDoc event. Even a matching shader digest identifies code only. Keep the two sets of counts separate.

Keep raw indices, caches, captures, translated modules, manifests, logs and derived reports private on local storage outside the checkout. The raw index can include resource and argument addresses even without payloads. Never commit these files or copy replacement shaders into a game or cache directory.

## Collect an index

For an authorized diagnostic run, use a build with the [diagnostics feature](../../../apps/jaxe/Cargo.toml#L41). Configure only that process before launch. The [recorder](../../../crates/jaxe-gpu/src/passrec.rs#L98) reads its configuration once. Start with other recorder switches and `JAXE_CAPTURE` unset. The latter also enables image capture.

```text
JAXE_RECORD=8f690b0f5dbbce02:c,9bfc2a16c35cb95b:c
JAXE_RECORD_CONSTANTS=0
JAXE_RECORD_FIRST=4294967295
JAXE_RECORD_POOL_MB=2
JAXE_RECORD_CHUNK_MB=1
```

- Preserve the watch order. Each prefix can match any stage. The `:c` suffix suppresses texture copies. The separate zero constant limit suppresses constant payloads.
- `JAXE_RECORD_FIRST` sets the detail cap per watch entry per recording frame to the largest supported value. The default is four. Later matches become additional count-only records without identities.
- The F8 toggle allocates readback buffers even for metadata. These settings request two 1 MiB chunks in place of the default 1 GiB pool. Watch for allocation errors.

1. Start before the interval of interest. Press and release [F8](../../../crates/jaxe-hle/src/modules/gameinput.rs#L759) once. The next present handles the toggle and the session starts at the following frame label.
2. Leave extra frames on both sides, then press F8 again. The stop takes effect at a present. Let the asynchronous writer finish. Check the start and stop labels in the diagnostic log against the first and last index headers.
3. Preserve one unchanged `record-toggle-<first>/index.txt`. The [base directory](../../../crates/jaxe-gpu/src/passrec.rs#L1400) is the capture folder if configured, then `JAXE_DATA_DIR`, then the process working directory. Preserve previous sessions before reusing a directory. The same first label can recur on another launch.
4. Remove the process settings and restart for ordinary runs. F8 stops continuous recording but leaves the recorder enabled. It changes [barrier folding](../../../crates/jaxe-gpu/src/host.rs#L13835) and [list parking](../../../crates/jaxe-gpu/src/host.rs#L15021). Do not use this run to measure performance.

## Read the commands

Run from the checkout root with Python 3.10 or newer. Set `INDEX` to the saved index. The exporter prints one JSON object to stdout and never opens payload files.

```sh
python3 -B reports/native_keys/capture/export.py "$INDEX"
```

For a subset, take `SHA` from the first output's `index_sha256`. Set `FIRST` and `LAST` to inclusive **submission-frame** labels independently identified in that session. The index carries no route position. Without those labels, report only the observed session.

```sh
python3 -B reports/native_keys/capture/export.py "$INDEX" \
  --index-sha256 "$SHA" --frames "$FIRST" "$LAST"
```

In `mesh-commands-v1`, `selected` contains the [aggregate counts](../reach/README.md), including watched mesh programs outside the target pairs. Each row in `commands` represents one detailed target record. Retain repeated pairs and zero requests.

| Fields | Interpretation |
| --- | --- |
| `index_sha256`, `exec_id` | Identify a recorder entry within these exact index bytes. IDs are assigned at recording and may appear out of order. |
| `recording_frame`, `submission_frame` | Present counter plus one at recording and at list submission processing. They can differ. |
| `submission`, `list_in_submission`, `list_id`, `pos` | Host submission ordinal, zero-based list index, host list ID and zero-based position among pending recorder entries. Clears and other watched programs occupy positions before filtering. |
| `pair`, `mesh`, `pixel` | Original stage IDs as logged. Trees and water use the two primary pairs in [amd_lod.rs](../../../crates/jaxe-shader/tests/amd_lod.rs#L7). The alternate water cutout is separate under `water_alternate`. |
| `kind=direct`, `groups_x` | Recorded X group request, capped at 65,535. |
| `kind=indirect`, `max_records`, `stride_bytes` | One indirect call, its record limit and byte stride. Actual argument count and dimensions are unknown. |

[Submission processing](../../../crates/jaxe-gpu/src/passrec.rs#L1180) drains pending entries for each list. An unsubmitted list can disappear. Resubmitting a list without recording it again can execute work without another entry. Lists crossing toggle boundaries and emulated paths can also escape the index. `capture_complete`, `completed_draws`, `actual_pipeline_variant` and `render_state` remain null. Zero matches means no matching records in the selected headers.

If validation fails, check for the exact watch list, consecutive headers, complete presents, missing positions or count-only and payload rows. Even a cleanly truncated file can look valid. Do not splice sessions or edit rows. For compatible capped or ring indices use the [aggregate reader](../reach/README.md). For identities, collect a shorter continuous session with the settings above. Limits are 64 MiB, 500,000 lines and 65,536 characters per line.

## Build a private replay bundle

On Linux use the [offline build prerequisites](../README.md#how-to-reproduce), including the locked Cargo dependencies, C compiler, Rust, `dxc` and `dxv`. Set `PRIVATE_CACHE` to a trusted, closed `created-shaders.bin` in VICPSHD1 format. Choose a fresh `OUT` path without spaces outside the checkout, game and cache directory. Its parent must exist.

```sh
python3 -B reports/native_keys/bundle.py "$OUT" \
  --cache "$PRIVATE_CACHE" --private-local-only
```

The flag explicitly permits private shader files on disk. The [ignored Rust test](../../../crates/jaxe-shader/tests/mesh_keys/screen.rs) uses a separate build and process. It selects the RX 9070 XT profile, wave limit 64, mesh wave32, native half, mask 16716287 and default counts. It compares ordinary and observed translations, then requests compact early keys in both directions only after structural approval. No production override is installed.

Read `$OUT/bundle/trees.json` and `$OUT/bundle/water.json`. Each `mesh-bundle-v1` manifest names the pair, mesh and pixel IDs, status, reason and available modules. Alternate water has no bundle.

- `ready` includes original mesh `ms`, pixel `ps` and distinct mesh candidates `ms_lt` and `ms_gt` for LESS and GREATER. `ps_quad` is the optional distinct quad-masked pixel translation. Readiness proves neither draw eligibility nor a capture match.
- `rejected` preserves originals after a structural refusal. `missing` indicates an absent cache record. `unavailable` covers translation, stage or candidate verification failures. Never substitute from these three statuses.
- Each `file` is relative to its manifest. `sha256` covers the complete DXV-signed module. `sha256_zero_digest` zeroes only DXBC bytes 4 through 19 before hashing. The tool requires signing to preserve all other bytes. Pixel modules include the result of a disassembly check for `dx.op.discard`. Its absence cannot establish pixel shader purity.

On malformed input, validator failure or interrupted output, keep the failed scratch directory private and retry with a fresh path after correcting the cause. Use only completed bundles. If original identities differ from the capture, stop and verify cache provenance and profile. Leave the captured pipeline unchanged.

## Synthetic checks

```sh
python3 -B -m unittest discover -s reports/native_keys/capture -v
```

The Linux tests compile pinned recorder functions against a synthetic host and sign synthetic shaders. They cover list reuse, selection, caps, malformed metadata, explicit opt-in, missing records, rejected pairs and indistinguishable variants. The full CLI also returned `missing` for both pairs and wrote no shader files for an unrelated cache record. Real target translations, F8 collection and hardware replay remain unverified.
