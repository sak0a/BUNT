# Observe native graphics commands for #69

This diagnostic applies to [BUNT baacf406](https://github.com/sak0a/BUNT/tree/baacf406cd04531b47001e67d7bddc84e809f4d5). Use the [plan](PLAN.md) and a dedicated disposable source tree. No gameplay setting, shader output, descriptor binding or draw is changed by the observer. It changes recording work, allocations, output and timing. Do not mix it into a scored run.

## Reproduce

From this kit on Linux with Python 3, Git and Rust 1.98.1, point `checkout` at the full BUNT tree. Use an external temporary directory outside a Git working tree. The second check needs the MSVC Rust target and cached locked dependencies.

```sh
python3 -B verify.py "$checkout"
bash cross.sh "$checkout" "$(mktemp -d)/build"
```

The [portable checks](verify.py) apply [the patch](screen.patch), check the call sites, compile the actual gate, selected-slot scan and recorder against small CPU test doubles, and run those functions. Hardware objects, program parsing, hashing, queries and device state are simulated. [Root and descriptor rejection tests](fixture.rs) include a wrong PSO, stale argument, wrong table, wrong width, a zero quad, generation zero, copy in progress, lock contention and invalidated heap. [The record tests](records.rs) compare 482,040 arithmetic inputs with a wide oracle and detect missing and extra sidecars, invalid timestamps, a truncated list and a bad clock. They cover empty batches, compute indirect exclusion and end-of-window closure. All passed. Rust checking uses real GPU bindings and skips D3D12MA and SEH compilation. Native execution, capture completeness and visual parity remain unverified.

## Private capture on Windows, later

Prefer [the integrated preparation script](../prepare.py) for the complete diagnostic. Only for a standalone GPU check, use `python -B setup.py DISPOSABLE_SOURCE_ROOT` once. It checks source hashes, composes the existing #68 publication guard with the observer on temporary copies, then writes the disposable GPU sources. Use the companion route hook, which enables `jaxe-gpu/city-screen` through the HLE feature. Choose an absolute **nonexistent** directory in `JAXE_CITY69` under an existing private parent. Require both `JAXE_D3D12_DRED=1` and `JAXE_GPU_TIMING=1`. Use the native AMD device, default translation profile, native mesh path, fresh private caches and no replacements or overrides. Require a completed route and normal device health. Missing output is a failed capture. Keep all raw evidence private, including shader files and identifiers.

- [Selection](selection.rs) observes the pixel program chosen by `code(1)` at graphics PSO creation, including the actual quad variant and replacements. [The writer](city69.rs) computes SHA-256 with Windows BCrypt and saves each distinct PS to `<digest>.dxil`. This can include many unused programs. Count only joined command rows. A final guest width and AMD profile check is independent of the digest. A Wave32 guest can produce identical DXIL. The probe flag is the actual mesh bytecode override.
- [Binding](binding.rs) checks the selected PSO, root, final four-dword sent constants and both CPU constant sources, plus the two sent metadata addresses against the bound heap. In the quad variant, word three must be the host mask and match the actual bits. [BUNT skips zero coverage only when the first stage has no stores](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/crates/jaxe-gpu/src/draw.rs#L3633-L3685). The screen excludes a recorded zero mask and zero-count direct commands. It cannot observe occlusion, degeneracy, overdraw or active lanes.
- [The slot check](slot.rs) samples one slot under the maker lock with #68 range-copy and invalidation guards. It checks the key and both CPU mirrors. It also checks the current origin and pending slot changes while holding a nonblocking sweep guard. A failed sweep or snapshot stays unresolved. A small thread-local records the width for the matching successful raw SRV destination at the two `byteviews::srv` creation paths, after clipping. The maker writes that width under the same lock. Refused, typed, unmatched and oversized views fail the width gate. `bounded` requires the selected word to fit entirely in the observed view, no more than 2,048 bytes. Masking the slot and widening the multiply follow #69. Zero/CBV markers remain excluded. Partial constants can include zero-filled holes. The screen only establishes the value BUNT sent.
- Observation is at recording. The same list can run again and is counted per completed execution with its original recording frame. No lease protects the heap key, backing bytes or descriptor until execution. A successful screen cannot authorize any optimization. No allocations for a candidate or GPU readback of guest state are added.

## Evidence unit

The observer records rows in a separate per-list vector beside the existing notes. Original DRED strings and truncation remain intact. Each completed graphics-queue list contributes one batch through the full `slowest` pass, before sorting. The six-command diagnostic repeat is skipped. Frame is `frame::current()` at the recording hook. The route brackets collection. Its final tick closes the file logically without waiting for later submissions. Use interior origins and discard edge data.

`draws.csv` is a private headerless stream. `BUNT69` records batch, sequence, recording origin, kind, selected PS digest or dash, quad bit, host verdict, interval ticks and graphics clock frequency. `BUNT69END` records batch, row count and validity. Any invalid or incomplete batch invalidates the run. Reasons include unmapped queries, a list exceeding 4,095 timestamps for commands, failed ordinal joins, backwards stamps and invalid clock. `BUNT69FLY` records route updates. `BUNT69FIN` closes the stream with the last batch. The output mutex serializes whole batches and route events.

Only the native title draw, indexed draw and direct mesh marker paths are direct commands. Indirect graphics commands are separate even if the device executes no records. Internal blits, emulation, fallback work outside those marker paths and compute dispatches are outside the direct denominator. The interval ends at the next noted operation or list end, so it can include unmarked work and waits. The timing mode itself disables late submission. No milliseconds can be attributed to a pixel shader or claimed saved on this evidence. Stop for any capture failure, clock ambiguity, device issue or mismatch. Discard the scratch tree and return to the original build and caches.

## Graphics ExecuteIndirect extension

The previous #71 observer discarded the host verdict on every indirect marker. With this extension the same binding screen runs at the end of `prepare_for` for direct and indirect graphics commands. The [guest entry](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/crates/jaxe-gpu/src/list.rs#L3132-L3179) requires a single argument. The [host signature](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/crates/jaxe-gpu/src/draw.rs#L10300-L10327) contains exactly one draw, indexed draw or mesh dispatch argument for these rows. There is no root update in the signature. A guarded mesh draw rebinds the graphics pipeline before the screen. Split compute dispatches are excluded. Dropped calls and the separate emulation path never reach this marker.

The new indirect row appends three fields after clock frequency. Direct rows retain their original format.

| Field | Source and meaning |
|---|---|
| `op` | `draw`, `indexed` or `mesh` from the physical command signature |
| `max` | Unsigned 32-bit record limit passed to ExecuteIndirect. Zero forces the verdict `empty` |
| `counted` | 1 if a count buffer is passed, otherwise 0 |

The ordinal, operation, maximum and count-buffer presence must match the DRED marker. A mismatch invalidates the batch. The typed count flag comes directly from the optional count resource. A reviewer reproduced a false fixed-count classification with a conflicting sidecar. The revised writer rejects count disagreements in either direction. Each completed graphics submission contributes one interval even if it executes zero work. A candidate means the bound program and the CPU snapshot pass the packet screen at recording. A positive maximum says nothing about dimensions, count-buffer contents, pixel invocations or visibility. Never multiply time or candidate counts by the record limit. No extra argument-buffer reads, count-buffer reads, waits, queries or writes to rendering state are introduced by this extension.

Run the portable checks above. The fixture exercises the actual host method and writer with a selected quad PS, fixed and counted commands, all three graphics operations, a compute control, a zero limit and a limit of 4,294,967,295. Wrong operations, missing or extra sidecars, damaged markers and inconsistent limits must invalidate a batch. For the private one-lap diagnostic, verify that indirect rows appear separately and that direct-only totals agree on the same captured rows. If none appear, first inspect native mesh selection, the command path and capture completeness. A zero candidate count with unresolved or excluded rows cannot establish zero potential.
