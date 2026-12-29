# Texture objects made in play

A texture object of the title gets its card copy at its first use, on the thread that records the list or writes the view. That creation is a call into the graphics kernel. Two related layers logged single creations of 5 to 59 ms in play, each the longest frame of its seconds. Both used GeForce cards. What it costs on a Radeon card is not known.

## Read the cost first

`texture objects made on the threads that asked` appears in the log of every build, at most every ten seconds, when a texture was made since the last line, and at session end.

| Field | Meaning |
|---|---|
| `seconds` | Length of the stretch since the last line. Fields starting with `start_` count from the start of the run. |
| `at_first_use` | Made by a thread that records a list or writes a view. |
| `at_a_writes_end`, `at_a_submission` | Made when the title finished writing a texture that a view waited for, or by the next submission. These hold the lock of the table of textures. |
| `kinds` | The same creations by size, and `card_written` for targets, depth and unordered access. |
| `longest` | The longest one, with what asked for it, its shape and its bytes. |
| `table_waits`, `longest_table_wait_ms` | Threads that found the table's lock taken, and how long they stood. |
| `placed_by_the_title` | Streamed textures cut from D3D12 Memory Allocator's heaps. Not texture objects. |

Each group gives the count, the bytes, the total time, how many took 1, 4 and 16 ms or more, and the longest. Read the stretches during a drive, not the load before it. If no stretch of a drive has a creation of 4 ms or more, there is nothing to win there on that machine.
