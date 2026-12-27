# Mesh root packet replay

The paired GPU patch consumes the shader experiment's **host-only** user-data entries. Apply both patches together to 64b4941. Enable `jaxe-gpu/city-root-predecode` only. The GPU feature forwards to the shader crate and rejects a producer-only build at compile time. No guest slot, guest memory read, resource update or additional root argument is required. The experiment is off by default.

## Binding contract

- A native mesh stage must already carry slot 0, constant dword 1 at b0 index 1. Its entries end with a table from slot 2 at index 4. A leading constant dword 0 at index 0 is optional. The producer must prove the layout, uses and shader shape before emitting. The final two entries at indices 6 and 7 carry the same slot and dword with distinct host kinds 0x10a and 0x10b. Both layouts occupy eight dwords by `HostShader::user_data_dwords`.
- `Plan::of` checks the metadata once. On every bind, the normal loop resolves original entries. The two fields come from the **submitted** word at index 1 immediately before `Sent::constants` compares the whole packet. Missing, short and mismatched roots resolve exactly like the old word. No separate cache, descriptor lookup, extra root upload or independent stale-data lifetime is introduced. Guest updates can change the packet and a root signature reset forces resubmission as before.
- On a shader replacement, remove the private pair from the **clone** before appending any structure views. If the replacement fails, the original translation retains its pair. The shader producer must also exclude alternate diagnostic probe translations because `pipeline/host.rs` can select probe bytecode separately.
- `draw.rs` routes native indirect mesh through `prepare_for` and the same bind. `host_signature_made` creates one command argument without root writes. A future indirect implementation that updates root constants on the GPU would invalidate this assumption. Shader emulation has separate binding requirements and is excluded.
- Tagged cache records use VMP1 with the existing user-data encoding. VSH1 remains the encoding for ordinary shaders. The shared packed and loose cache decoder checks the tag, stage, source, order, row and pair. Existing integrity checks still cover the entry. This complements the shader producer's key change. `pipeline/blobs.rs::name` includes the root bytes and selected bytecode. These cache and dispatch paths were inspected in source. The offline test exercises the codec and root binding directly.

## Reproduce in a disposable directory

Use Linux with Git, Python 3 and Rust 1.98.1. Set KIT to this directory, BASE to a clean #66 checkout and OUT to a **new** directory. To include real translator outputs, append one or more emission directories containing paired .words and .dxil. Each file pair is replayed through cache round-trip, binding and graphics root capture. Passing no directories runs just the deterministic fixture.

```bash
python3 -B "$KIT/replay.py" "$BASE" "$OUT" "$EMIT/fixed-base" "$EMIT/fixed-on" "$EMIT/exact-on"
# Optional Windows target type check of the extracted fixture
(cd "$OUT" && rustc --edition 2024 --target x86_64-pc-windows-msvc --emit metadata --cfg 'feature="city-root-predecode"' main.rs)
```

The Python driver patches a scratch copy. It extracts the real shader codec, root setters and storage, user-value resolver, old and new binding loops and constants comparison. It supplies the agreed shader constants, a fixed made-table result, a D3D call recorder and stand-ins for unrelated state. The old loop is deliberately handed the new metadata to make the failure observable. With source 0xffffffff the old unknown-kind fallback emits 0/0. The new loop emits 1023/2097136. This is a negative control for an unpaired implementation.

The offline fixture passed every low-27-bit pattern with varying high bits (134,217,728 pairs), 65,536 changed sources with repeated binds, zero and missing inputs, wrong root class, partial writes, storage spill, compute isolation, list invalidation, both row layouts, 32 invalid tagged records, truncated records and the replacement clone. Disabled output remains compatible with ordinary entries and rejects tagged records, including disguised markers with ordinary magic. The shader-only build fails as required.

This does not execute a graphics pipeline or validate arbitrary real guest layouts. The arithmetic domain test calls the extracted helper. The binder test separately exercises packet updates. No hardware time or eligibility estimate follows. The opt-in plan check and two stores may offset any shader savings. Hold until the full release and diagnostics builds pass, matched cache and indirect dispatch replays exercise actual eligible draws, and the hardware and visual checks in the plan pass.
