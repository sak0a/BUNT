# Texture record pool

The game keeps 40,000 records of the textures its streaming knows and ends itself (`0x80000003` at `+0x3E425DA`) when one more is asked for, after a long session or a mission change (#436). With the Series X and PS5 Pro console choices the pool is made for 60,000. It uses about 0.65 MB of additional heap space.

Series S sizes that heap for less memory and keeps the original 40,000. Set `JAXE_TEXTURE_RECORDS=60000` before launch to raise it there too, or `JAXE_TEXTURE_RECORDS=40000` to keep the original size on any console choice. Other values keep the original size.

Extended play and reuse of the additional records remain unverified. The log line `hook: the title's texture record pool made` gives the count the game asked for and the one it got.

# The game's other pools

The game makes most of its pools once at the start, with a fixed number of places, and ends itself when one is full. Once a minute, at the end of a run and in a crash report the log says how full they were: `title pools, most taken / places (now): models 50212/55000 (45044), ...`. Eleven have names there. Behind those are the heap they come from and, of all the others, the fullest five by where the game makes them. `JAXE_POOL_COUNTS=0` turns this off.

| Pool | Places | The game ends at | What BUNT does |
| --- | --- | --- | --- |
| Models | 55,000 | `+0x5248F91` | The game already unloads what was used the longest ago when its table of all models is full, but that has 60,000 places. It now goes by this pool too. `JAXE_MODEL_ROOM=0` turns it off. A number makes it unload from there on, for a test: `JAXE_MODEL_ROOM=40000` |
| Records of objects that are near | 1,500 | `+0x515566B` | With none left an object goes without, as some always do. `JAXE_OBJECT_RECORD_GUARD=0` turns it off |
| Pieces of the lists of files the game waits for | 104,000, or 70,000 as Series S | `+0x3E42D40` | 200,000 with `JAXE_POOL_ROOM=1` |
| Lists of what stands in the world | 25,000 | `+0x43585C` | 50,000 with `JAXE_POOL_ROOM=1` |

`JAXE_POOL_ROOM=1` also gives 3,000 records, and 14 MiB more to the heap these come from. It is off: no long session has been played with it here. More places put the end off if something is never given back. They do not mend that. None of this is stored in a save.
