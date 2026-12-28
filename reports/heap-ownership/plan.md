# Ownership trial

Base #67 at `412e3007ae58d1cb4707d2417d8fff97eaa9ba70`. Its prefix adapter accepts a caller's unsafe proof of a stable descriptor heap, matching original metadata and resource lifetime. The experiment must reproduce the stale-table and stale-payload hazard, then prevent both without GPU readback or a fence wait in the writer.

- Compare a captured metadata prefix with a separately owned immutable generation. Try mutation, reuse, pending copies, failed preparation, invalid completion, capacity exhaustion, stale keys and invalid inputs. A coherent table alone cannot certify live resource contents.
- Keep the V2 ABI and exact verified PS. For an isolated, single-root case compare a full immutable replay with materializing only the single reachable raw view. Check output against the original word and a negative control. Count payload and table bytes separately from allocation or timing.
- A missed writer, a mismatched observable word, an unsupported route reaching the GPU, a released in-flight owner or a device-loss retry blocks that path. No replacement of live BUNT defaults. Use an unmodified checkout with original PSOs for rollback.
- Future native trials need isolated hardware validation, visual parity, proof of actual busy-city eligibility, two matched warm ABBA blocks, a net gain of at least 0.1 ms/frame above repeat noise after all CPU and GPU costs, and no new hitches, memory pressure or device failures. Control with sparse updates and stress with launch, load, rapid stream and camera changes.
