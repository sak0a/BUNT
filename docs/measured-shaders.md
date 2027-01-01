# Shaders measured on an RX 9000

Eleven compute programs of the game run in a shorter form on a Radeon RX 9000. They are meant to give the same picture in less of the card's time. Every other card keeps what it had, until somebody measures them there.

## What they are

| Folder in `shaders/replace` | What is in it |
| --- | --- |
| `by-hand` | Programs of the game written anew in HLSL by the Coroq contributors, with changes of our own. Before, the translation of the game's own program ran. |
| `tight` | A shorter form of a replacement that BUNT has in `fast-cs`. Each was compared with that one text, and runs only in its place. |

| Program | Folder | What it makes |
| --- | --- | --- |
| `8cb27ccf2d50c606` | `by-hand` | Evens out the indirect light around each light probe |
| `5cf00dc39042edaf` | `by-hand` | Shadows of street lamps, headlights and lamps in rooms |
| `71883e40620a567a` | `by-hand` | Reflections on solid things, kept steady over time |
| `a53a7977fe762268` | `by-hand` | Light on what the rays of the near light probes hit |
| `2fe078146e7045ff` | `by-hand` | The same for the large tiles |
| `3d002bca51069e01`, `f753697c1c03772b` | `by-hand` | Blur of what is seen through see-through surfaces, along x and along y |
| `191ecaed66eea3b1` | `tight` | Shadows of the sun |
| `f0c91b4d2578f5bf` | `tight` | What each surface is made of: wet, coated, leaf, skin, and its second normal |
| `2dc364df5d3278b8` | `tight` | Indirect light on most surfaces |
| `940c2635dc1312f4` | `tight` | Indirect light on skin and leaves, also from behind |

Both folders have more programs than these. They are off, as they were not measured with the others or brought too little: `5a51983c7d66607b` in `by-hand`, and `34fb51b8a0312e82`, `6d7fe7745ab9c6d8`, `a25ed0e3d4d521ba` and `f22a76fcb967ee59` in `tight`.

## Measured

One PC with a Radeon RX 9070 XT, 2560 × 1440 at native scale, ray tracing on, one drive of our own, driven twice each way with nothing else changed:

| | Without | With |
| --- | ---: | ---: |
| Frames per second, first and second pair | 57.14, 56.99 | **59.13, 59.22** |
| Time of a frame | | **0.59 and 0.66 ms less** |
| 99 % of the frames are faster than | | **0.16 and 0.46 ms less** |

One card and one drive are no promise for others.

## Which card runs them

The engine looks at the card it draws with, not at its name. An RX 9000 (Navi 48, Navi 44) with AMD's driver under Windows runs the eleven. This is the same from BUNT.exe, BUNT Classic and the engine alone.

| Switch | Nothing, or `auto` | `0` | `1` | Hashes with commas between |
| --- | --- | --- | --- | --- |
| `JAXE_BY_HAND_SHADERS` | the seven on an RX 9000, none on other cards | none | all in `by-hand`, on any card | these, on any card |
| `JAXE_TIGHT_COMPUTE_SHADERS` | the four on an RX 9000, none on other cards | none | all in `tight`, on any card | these, on any card |

Put them into **Advanced switches** and restart. A list replaces the default: name every program you want.

What goes before them:

- **`JAXE_FAST_COMPUTE_SHADERS`.** A tight program needs its base from `fast-cs`. The launchers turn that folder on for RDNA cards. With `0`, or a list without the base, the tight one stays off as well, and what runs is what ran before. Programs by hand do not need it. The engine alone has no word about it. There an RX 9000 takes the four tight programs and nothing else from `fast-cs`.
- **A shader pack of your own** (`JAXE_SHADER_REPLACE`). Its file for a program always runs in place of ours. The eleven are found only if the pack has the two folders, so only in a copy of ours.
- **Radeon lighting** (`JAXE_RADEON_LIGHTING=1`) has its own forms of three of the tight programs and keeps them. The sun's tight form goes off with it, because it leaves `fast-cs` off. The seven by hand stay on.
- **Denoise** (`JAXE_MOTION_DENOISE`) changes `34fb51b8a0312e82` alone. All eleven stay.
- **Ray tracing off.** The two gathers then have a form of their own (`rt-off-indirect`) and keep it where the launchers turn `fast-cs` on.
- **Counters** (`JAXE_LIGHTING_STATS`) put their own forms in place of the gathers.
- **Photo mode** draws with the same programs, so they run there too. No pictures of it were compared.
- **The older engine** for RX 6000 knows neither switch and has neither folder.
- **Other drivers**, as RADV on Linux, compile these programs in another way. They stay off there.

A program by hand also looks at what it is given. Where the game's program hands over something else, as another version of the game might, the translation runs and the log says so.

## After an update

No shader is translated anew, as nothing in the translator changes, and no other pipeline is made anew. On an RX 9000 the driver compiles eleven pipelines once, those of the programs above. On other cards nothing is made.

**Compile Shaders** makes them with the rest. Without it they are made at the first start, while the game loads, as all pipelines the game has used before. How long the eleven take was not measured. On the same PC 74,021 pipelines took 855 seconds, eight at a time, so 92 ms each on average. These are larger than most. The earlier pipelines stay in the cache, so a switch turned off needs nothing new.

## The compiler of the release

`build.rs` takes the `dxc.exe` that `DXC` names, or that of the newest Windows Kit. On the machine of the release workflow (`windows-2025`) that was DXC 1.9.2602.17 for v2027.01.01.1. With it `2dc364df5d3278b8` and `940c2635dc1312f4` gave every value of today's programs on a software device. With 1.9.2609.5 and 1.10.2611 the last bits of some values differ, by at most 4 millionths. Nobody pins the Kit of that machine, so the build warns when the compiler is another one.

`tools/build_windows.py` packs the compiled files of both folders and stops if one is missing.

## Compared

- Each program by hand against the game's own on an RX 9070 XT, in made-up scenes: `by_hand_gpu_tests.rs` and `by_hand_room_tests.rs`. What is written as halves or as whole numbers is the same but for the few values the tests name.
- Each tight one against its base, in made-up scenes on a software device ([tools/tight](../tools/tight/README.md)) and on an RX 9070 XT (`tools/compare_tight_shaders.cpp`).

How a program gets into either folder is in the [README of the replacements](../shaders/replace/README.md).
