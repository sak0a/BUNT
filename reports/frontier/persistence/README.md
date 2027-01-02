# Can a shader publish while the pack writer stalls?

On BUNT `703aff4925589195a9a1145e29b9709be2002028`, a blocked pack mutex kept the synchronous fixture's translation permit occupied and its shader unavailable. A bounded worker let the fixture publish that shader, release its permit and serve a different miss before the second loose file existed. Filling the queue restored the synchronous stall. This demonstrates an ordering change under a forced dependency. It gives no estimate of stall frequency, launch time or FPS.

## Reproduce on Linux

From the checkout root, with Python 3.10+, Rust 1.98.1, offline Cargo dependencies and an external scratch directory, run

```sh
python3 -B reports/frontier/persistence/run.py "$(mktemp -d)"
```

Leave `JAXE_SHADER_AUDIT` unset for the zero-conversion check. Each invocation keeps an isolated project, two loose caches and a synthetic snapshot in scratch. The runner verifies four source hashes, seeds the project's lockfile from the checkout and links the local shader, pipeline and Tracy crates. It changes no engine files. One named test, `publication_and_drain`, uses one process because the real writer and pack are global singletons. The mutex owner supervises scoped producers with five-second channel deadlines. On a publication timeout it releases the lock before joining the producer. The runner builds first, then launches the test binary directly with a 30-second watchdog so a deadlock cannot leave a test child behind. These deadlines guard test liveness only.

## Where the dependency occurs

- [Shader translation](../../../crates/jaxe-gpu/src/pipeline.rs#L515) holds a [translation permit](../../../crates/jaxe-gpu/src/pipeline/compile.rs#L116) across the cache call. The outer [OnceLock](../../../crates/jaxe-gpu/src/pipeline.rs#L421) publishes only after its initializer returns. The driver has a separate gate.
- The [cache miss](../../../crates/jaxe-gpu/src/shader_cache.rs#L405) verifies the new entry, [stores it atomically](../../../crates/jaxe-pipeline/src/cache.rs#L71) and calls [remember](../../../crates/jaxe-gpu/src/shader_cache/packed.rs#L78). Loose hits also call remember. The first-run writer serializes key, length and payload writes under one mutex. When an existing pack opens successfully, there is no initial writer. Pack hits bypass these writes.
- The fixture holds that writer mutex and signals just before the actual lock attempt. It observes the shader cell and active permit count separately. A permit limits translation concurrency. It does not lock the pack.

## What the test covers

The runner extracts the original `cached` function and a second copy that redirects only persistence. Both retain the real converter, keyed checksum, codec and read path. Linux file bytes replace Windows mapping. The pack append, duplicate check, index, lookup, close and compiler gate come from the checkout. The isolated gate has one slot. A fixture OnceLock stands in for the renderer's surrounding initialization.

Two synthetic vertex layouts use Jaxe's unpack vertex and quad mask pixel emitters. Their distinct DXIL containers pass parsing. Fixture input tags and a fixed identity replace game inputs and device probing. Migration is inactive. The test verifies identical sealed bytes for matched synchronous and queued inputs, rejects a truncated snapshot and wrong key, repairs corrupted loose bytes, and propagates a conversion error without enqueueing it.

| Control | Observation |
| --- | --- |
| Four outstanding jobs and 64 KiB of payload capacity | Four jobs were accepted. The fifth fell back synchronously and held a permit until unlock. Four loose writes succeeded including the fallback. One accepted job was a loose hit needing only pack insertion. |
| Aggregate byte limit | Two payloads fit individually. At one byte below their combined capacities, the active job forced the second onto the synchronous path despite four free job slots. A one-byte limit also forced synchronous fallback. |
| Same key before loose publication | Two calls on one cell converted once. A separate cell converted the same key again. The pack index rejected no duplicates because the writer kept only the first entry per key. |
| Failed loose store or disabled pack | Blocking shard creation left a readable pack copy. A read-only pack handle disabled the writer while leaving a loose copy. The original reader recovered six pack hits and one loose fallback without conversion. |
| Both stores unavailable | A second blocked shard after pack failure still allowed the caller to receive its shader. One job was accepted, the drain reached zero pending bytes and jobs, and one loose store failed. Neither copy existed. A fresh cell through the original reader converted again. |

The [engine shader map](../../../crates/jaxe-gpu/src/pipeline.rs#L131) interns original containers by full digest. Calls on one interned shader share the regular translation cell and, separately, the quad cell. The independent-cell control demonstrates the boundary of pack deduplication. It does not predict duplicate conversions between ordinary callers sharing the same cell.

`accepted` counts asynchronous admissions. `fallback` counts caller-side attempts. `loose_writes` and `store_errors` count loose-store outcomes across both paths. The real pack append has no success return value. The test verifies persistence through byte comparisons and reopening the index. A drained queue alone proves neither persistence nor crash durability.

## Integration limits

The queue charges allocated payload capacity including the active job. It excludes caller allocations and fixed channel metadata. The synchronous fallback may block or overtake outstanding writes. Pack deduplication does not prevent repeated work if another cache reader arrives before the loose file exists. A production trial should avoid queueing loose hits when the pack writer is inactive, preserve synchronous operation on spawn failure and for offline preparation, and expose write failures and queue saturation.

Explicit drain consumes the sender and joins the worker. It can wait indefinitely for stalled I/O. [Title shutdown](../../../crates/jaxe-hle/src/modules/lifecycle.rs#L580) calls [save_pipeline_cache](../../../crates/jaxe-gpu/src/pipeline.rs#L1221), flushes logging and calls `TerminateProcess`. That existing save drains pipeline blobs and creation lists. A new shader writer needs its own explicit close before termination. Stop accepting jobs, quiesce producers, drain within a defined budget and report outstanding work. Relying on destructors would risk losing accepted entries or leaving a partial snapshot.

Keep [offline precompile](../../../apps/jaxe/src/main.rs#L357) synchronous. It audits immediately after precompiling and reports completion including writes, with an explicit process exit when no jobs ran. Repacking also needs completed writes before it closes and replaces the snapshot. Windows sharing, mappings, device acceptance, real game shader translation, process restart and gameplay remain unverified. No performance timing was collected.

Trace permit wait, translation, loose write, pack lock and append separately from driver creation on empty-history launches. Drop this approach if persistence seldom overlaps a blocked first draw, saturation is common or work just moves to shutdown. Compare matched cold starts and warm restarts including memory, tail intervals, dropped draws and independent visual checks before considering a runtime change.
