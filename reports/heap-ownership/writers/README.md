# CPU publication boundary for the 1,024-slot prefix

[Plan](plan.md). This probe applies to BUNT #67 at `412e3007ae58d1cb4707d2417d8fff97eaa9ba70`. Its opt-in Cargo feature `city-prefix-capture` exposes `HostHeap::capture_prefix` in the disposable GPU crate. The stock application never calls it. This function observes the host metadata **at one instant**. A capture does not confer ownership of the source descriptors, title records, resource contents or a GPU heap. Do not bind a live heap against this snapshot.

### Writer audit

Paths below are relative to `crates/jaxe-gpu/src` at the base revision. The test pins the complete Rust source tree so new paths trigger review.

| Boundary | Observation and guard |
|---|---|
| Initial creation | `descriptor.rs` publishes the host through `OnceLock` after replay of pending writes. `descriptor/host.rs` zeroes both mappings and shadows before first publication. A failed initial null fill permanently disqualifies capture. Require a view heap, both mappings, an enabled stride mirror, at least 1,024 title slots and dynamic slots above them. |
| Creation, copy, bind and refresh | `mirror`, `mirror_by` and `remake` enter `HostHeap::make_from`. The fast made hit only reads. Every title stride write in `note_buffer` and both title shift publication sites in `make_from` and `clear_host_slot` are inside `made`. AMD may publish stride after shift, other cases before. Take `made.try_lock()` once to capture all pairs and keys. Contention or poison declines. No per-slot lock acquisition or mapped-memory readback. |
| Range copies | `descriptor.rs::copy_simple` copies guest memory, then mirrors individual slots. `copy` groups several such ranges. The maker mutex can be free between slots. Bracket both calls, including nested copies, with a conservative global counter. A copy cross-check under the maker lock excludes partial mirrored ranges. Panic or counter exhaustion prevents further captures. Unrelated copies can cause false refusals. |
| Release and delayed work | `unmake_shown` and `reclaim_pool_views` use `made`, but `unmake` need not reset metadata. Deferred buffer writes can leave a zero key with nonzero stride. Refuse the entire prefix for any such slot or a generation-zero nonzero key, including `REMADE_AWAY`. A stale `made_fast` hit cannot alter the copied data. A held key can describe an older view. Keys are observations and never proof of current resources. |
| Staged and dynamic slots | `descriptor/stage.rs` writes through an `Arc<Shifts>` beginning above `dynamic_base + SINGLES`. `raw_at`, `raw_uav_at`, null helpers, `make_held` and `make_null_for` update separately owned slots. `release_batch` checks the dynamic base. A foreign shift into the prefix permanently invalidates the probe before its shadow write. Every shift in the prefix is checked at full u32 width before the byte shadow can truncate, including a 260 → 4 alias. Acquire/release covers that invalidation. |
| Native escape | The only external `host.cpu(slot)` caller is a diagnostic address lookup in `draw.rs`. The D3D12 heap object is accessible elsewhere and the guest can write its own records. Neither a lock on host metadata nor a matching key proves those contents, command-list ownership or payload lifetime. Any unknown, raw, stale or mutable backing needs an independent owner or must decline. Never treat a shader-visible descriptor heap as a CPU copy source. |

`PrefixCapture` owns 8 KiB of pairs and **another 8 KiB of recorded keys**. Its heap ID stays with this heap's shift table. Heap identity and observation serial use a single checked process-local counter. A serial distinguishes successful reads, even when no writer changed anything. It cannot certify a stable generation on its own. Copying finishes before unlock. Allocation happens before trying the mutex. The snapshot owns no lock, resource or mapping and never waits on GPU completion.

One global counter on copy paths, release stores for changed shifts, allocation and a critical section scanning 1,024 entries are potential costs. Writers can briefly wait for the maker lock. This probe has no production performance recommendation. It can legitimately decline every heap in a real capture. Measure refusals and contention independently before considering reuse.

### Reproduce

From the repository root with Python 3, Git, Rust 1.98.1, the Windows MSVC Rust standard library, locked offline dependencies and Bash, run

```sh
kit="$PWD/reports/heap-ownership/writers"
python3 -B "$kit/replay.py" "$PWD"
bash "$kit/cross.sh" "$PWD" "$(mktemp -d)/cross"
```

The scripts copy `capture.rs` beside the patched `descriptor/host.rs` for the full crate check. For a different report folder set `kit` to this directory. The cross check builds Rust type information for enabled, diagnostics plus bench, and disabled configurations, with native D3D12MA and SEH compilation skipped and BLAKE3 pure Rust. It never uses a Windows device.

The portable test uses the actual capture method, extracted stride store and shift code. Ordinary RAM stands in for private test mappings and the harness supplies the maker lock, index, stride and view classification. Forced readers see the impossible pair [8, 4] in both legacy store orders and decline under the new rule. It checks all 1,024 slots, 65,536 rewrites and 4,096 concurrent attempts, nested range copies, poison, stale keys, ID exhaustion, missing mirrors and the truncation alias. The number of successful concurrent attempts depends on scheduling. The test separately requires success before and after the writer. It does not exercise title calls, D3D12 device code, a real resource graph or GPU retirement.
