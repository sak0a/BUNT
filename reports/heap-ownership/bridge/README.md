# From owned input to a one-draw heap

The [control](../lease/README.md) rebuilds a private heap and arena from moved CPU words. This extension adds an immutable source, an exact cache and an optional smaller layout for one reviewed pixel shader. See the [combined runner](../README.md) for prerequisites.

## Publication

1. A replay producer owns all 1,024 slots and their words. `View::from_structured` uses BUNT's pinned `raw_window` for a **structured guest view lowered to a host raw SRV**. The backing starts at word zero. Guest RAW addressing uses different strides for metadata and window calculation and is excluded. No foreign addresses, devices or live descriptor handles are imported.
2. `Source::publish` validates the whole edit set before modifying anything. One outer mutex protects metadata, a nonwrapping revision and immutable payloads as a unit. Duplicate or out-of-range edits fail. Capture uses the same [prefix observer](../writers/capture.rs) as the writer experiment. It compares all keys, strides and shifts with the actual retained rows before returning an immutable reference. Metadata alone cannot construct this source.
3. At most three distinct snapshot generations per source can be held concurrently. An unchanged generation shares a reference. A writer can replace rows without waiting for GPU retirement. Contention, poison, counter exhaustion or insufficient capacity decline the experiment. This is a snapshot count limit, not a byte limit. References held by callers and materialized scenes need their own accounting.
4. `Frozen::materialize` builds all rows or only the proved reachable row, setting other private slots to actual null descriptors with zero metadata. The [sealed scene](../lease/owner.rs) rechecks the selected dword address including alignment, checked multiplication, addition and raw view bounds. The source lock is gone before constructing any D3D object. `Source::submit` is an in-crate path in the disposable host. An external harness can only call `Trial::submit_raw` with moved CPU words.

## Why this projection is narrow

The [runner](check.py) requires exactly the PS, V2 sidecar, companion VS and serialized root signature pinned by [prepare](../lease/check.py). In the reviewed DXIL, `b0[1] & 1023` feeds the **same SSA value** into the paired lookup and sole dynamic heap access. The only other binding is b0. The shader never creates a handle to either legacy root buffer. Visibility uses `b0[3]`. It cannot change the selected slot. All four constants are recorded on a private list with no opportunity for another draw, indirect arguments or subsequent root changes. No other PS, VS, profile, ABI or layout can be substituted by these runners.

`--compact` applies [a separate patch](compact.patch). The shader still has valid root SRVs for 1,024 strides at byte 0 and 1,024 shifts at byte 4,096. Raw data starts at byte 8,192. The table at t1 space8 is **a separate 8,192-byte typed buffer**. Every raw start remains 16-byte aligned, with zero padding. The maximum private arena is 2,105,344 bytes. This narrower contract is specific to the private replay. Any original shader or wider domain needs its own original list, PSO, descriptors and full allocations.

## Reuse after completion

[The memo patch](memo.patch) extends the scratch bank with a consuming callback. Only a signaled, active lease with the exact healthy fence value 1 can return the arena. Drop the completed job first, then move the resource into one private return slot in the same trial. Plain Drop, idle polling and pre-submit rejection never populate it. An uncertain submit, post-bind panic, diagnostic change at completion, invalid fence or device removal prohibits reuse. No alias to the arena is parked in the cache while the draw is pending.

[The key](memo.rs) compares all rows, SRV starts and lengths, padding and raw data, including bytes the next draw will not access. Changing an unseen bit misses. Matching bytes with different view lengths also miss. Root constants are validated on every submission and recorded afresh. A hit skips the upload allocation and map/copy, still debits the device's entire reported allocation size and rebuilds the heap, V2 table, target, queue and PSO. A miss drops the old arena before replacement. The typed upload and staging costs remain. No fence waits are introduced. A real shared-heap design needs a new proof.

## Evidence

Run each command with `prefix` from the [combined runner](../README.md).

```sh
python3 -B reports/heap-ownership/bridge/check.py "$PWD" "$prefix"
python3 -B reports/heap-ownership/bridge/check.py "$PWD" "$prefix" --compact
```

The legacy build passed 18 tests. The compact build passed the same coverage plus two layout checks. Both type-checked for x86_64-pc-windows-msvc. [The independent address oracle](audit.rs) walks every slot with high index bits set, both full and projected layouts, nonzero starting elements, varying padding and the last valid element of each view. It checks 2,048 fetched words and 4,096 invalid requests per layout. Both normalized outputs have SHA-256 `6dd351e7dc475c2a4f03c36c636b6a4ac58f31efaa0dd013f557b43e0dcda8d6`.

The synthetic accounting test changes the selected payload at a controlled interval while varying the root index. It models 64 fully retired submissions. Bytes are logical writes only. Real workloads can miss every time.

| Selected payload changes | Arena misses | Legacy bytes written | Compact bytes written | Separate V2 bytes written |
|---|---:|---:|---:|---:|
| Every draw | 64 | 1,073,758,976 | 541,440 | 524,288 |
| Every 16 draws | 4 | 67,109,936 | 33,840 | 524,288 |
| Only on first draw | 1 | 16,777,484 | 8,460 | 524,288 |

The model omits CPU comparison and rebuilding costs, transfer granularity, allocation rounding, residency, synchronization costs and any overlapping work. No game traces or native device performance are inferred.
