# Credits and licences

BUNT is a modified version of [Jaxe](https://github.com/JaxeMaster/Jaxe) by JaxeMaster and contributors, and is distributed under the [GNU GPL v3.0 or later](https://www.gnu.org/licenses/gpl-3.0.html). What Jaxe took from others is credited in its README and in its code, and those credits are kept.

This list has what BUNT added on top of Jaxe. Every project in the first table is GPL-3.0-or-later. **Taken**: places in the game, values, instructions or code, adapted here. **Idea**: written anew after their finding.

## Projects whose work is in the engine

| Project | By | Taken | Idea |
|---|---|---|---|
| Jaxe, after the version BUNT is built on | SovietBearz0r | Which two programs of the sun's shadow have to wait, the recorder of lamps with its viewer, the source of a copied ray structure kept until its list has run, spare buffers of the list threads that nobody waits for, a vector of a record copied from any place | |
| LarpCity | gamingwithhomie, DanteP, r3d, ZakME, Jadezor, PandaChanMan, saurabhbhoir456, vanya890 | Shader corrections (lamp shadows, far lamp profiles, light history at Low), last texture level, ray hit records, pool count of the streamed levels, start of the allocator, several game guards | Order of copies and barriers, held copies, reading geometry in place, live ray tracing pages, log of ended views, 16-bit depth bias, streamed memory that stays committed (off) |
| Clancy | ka1qux | List of pipelines that appear only in play (used unchanged), near detail, waits for frame pools and recording jobs, room in the object list, rules for ray tracing geometry without a place | Pipelines asked for at bind, creation of textures outside the lock |
| Mandy | OreoFR, underlight3d | Samples past an edge, rays without a direction, skin light tile, view heaps kept for running work, bound for the corners of one mesh program on an RTX 50, the level of textures read behind a branch on a GeForce, which three programs read a material back (off) | Switching a feature by turns, two faults of the memory watch |
| Tequila | recompdev, IB_U_Z_Z_A_R_Dl | Whole numbers for ray records, sizes of texture heaps (off), where the blurs by hand round to halves, where the game keeps its list of async compute passes (off), the jump of the exposure with the phone (off) | Order of far windows, small shared heaps, heaps made outside a lock |
| Darner | TrustNo1, trustno1-coder | Light grid edges, power of zero, tile balance, end of an upload job (off), script lists | Joined submissions (off) |
| Coroq | InternalEXE and contributors | Glass under water (off), reflections, eight programs by hand, seven of them on for an RX 9000: filter of the light probes, shadows of the lamps, reflections over time, blur behind see-through surfaces, light of what the probes' rays hit | Upload heaps that stay, locks of 128 bytes (off) |
| hustler-amd | Macko, Qempie | Why the glow of lamps pulses with FSR, and how to keep it steady (off) | |
| hustler-amd-steady | kratos78230 | Changed entries of the card's table (off), used part of buffers (off) | Ray tracing heaps made ahead (off) |
| LNX-xsp | its authors, Linox IDK | How a stack is read in a freeze, two game guards | Placed rows without waiting, the water's edges among the render targets that get memory of their own |
| GimzzyLarp | gimzzy, Ibn-batutta, crsN | Wait for the window culling pipeline, game guards | |
| larp-more-better | its authors, LMB, geanpn | Tile balance, two game guards, how far the game looks while aiming (off) | |
| Suspect | DKSuspect | Every page of constants, object list | |
| Vodka Continued | switchboy, BigBungus1234 | Wait for a job context, the jump of the exposure with the phone, by way of Tequila (off) | |
| VODKA | skuza, man4red, faisalkindi, 0-afk620, sanleesam, grosterr, Baboi2 | Reflections after full size, new copies in every view heap, object list, why far windows are all white at night, after larp-ultimate (off) | Cache write-back left out (off) |
| vodka-rdna, vodka-rdna4 | VGLALALA, ren | Complete texture after a missed piece, fence of a slot | |
| Palmline | DismalWraps | Object list, stale jobs | |
| NEAT | clemthohere | Three reflection programs | |
| kaixabank | kaix777 | Five more ray programs without boxes | |
| victory-bogdy | its authors, jstBRA, ly05010419 | The sun's shadow, the material masks and the two final gathers, by way of Jaxe, in a shorter form here for an RX 9000 | |
| PengVIn | its authors | Detail points, missing parts, by way of LarpCity, Mandy and Jaxe's Linux tree, the render targets that get memory of their own | |
| Shiraz, QFV | 2archiver, their authors | When that list may change, the check of the function that copies it (off) | |
| QFV | Lewis Wood | How the game's pool of view slots gives and takes | |
| VIvidia, LarpRTX, Bedrock | their authors | | Remembered buffers (off), wait at a present (off), records for measuring |

Single faults were found by CoinTosser, Edynu, manupa14, Pipodi and others named in the code. Some things came by way of a second project of this list. The commit of each change names the project, its revision and the file.

## The launcher

| What | By | Licence |
|---|---|---|
| Structure, search, benchmark history and parts of the backend | [vicity](https://github.com/saka-at/vicity) | GPL-3.0-or-later |
| Icons | Fluent UI System Icons, Microsoft | MIT |
| Logo of Fluxer | Fluxer Platform AB | CC BY-SA 4.0 |
| 10 background photographs | named in the launcher and in `launcher/schema/backgrounds.json` | Unsplash License |

## Components

| What | Licence |
|---|---|
| mimalloc 3.7.3 (memory allocator, new version) | MIT |
| D3D12 Memory Allocator, NVIDIA Image Scaling, VI-Ultrawide, fast-bcpack and what it is built from | MIT |
| Quicksave by SavageCore, changed here | GPL-3.0-or-later, source in the package |
| Kerosene by ACDevkit, changed here | MIT |
| FasterMP | GPL-3.0, Jaxe's patch is in the package |
| OptiScaler, MFG Unlocker | GPL-3.0, MIT, texts in `optiscaler` |
| FSR libraries by AMD | AMD's own terms |
| DirectX 12 Agility SDK 1.621.0 and Visual C++ runtime 14.50 by Microsoft | Microsoft's own terms. The right to pass the Visual C++ runtime on comes with the Visual Studio licence of whoever builds with it. |
| SDL 3.4.20 by Sam Lantinga and contributors | zlib |
| `steam_api64.dll`, © Valve Corporation | No licence text comes with it. Valve's terms are the [Steamworks SDK Access Agreement](https://partner.steamgames.com/documentation/sdk_access_agreement). |
| The saves in `saves` and `bench/save` | from Jaxe's package, unchanged |
| Rust and npm packages inside `jaxe.exe` and `BUNT.exe`, and Microsoft's WebView2 loader | named with their texts in `licenses/rust-and-npm-packages.txt`, `licenses/rust-standard-library` and `licenses/webview2` |
| Intel XeSS and optional mods | their own licences, with the download |

The package has the texts in `licenses`, or beside the files.

BUNT is not affiliated with or endorsed by AMD, NVIDIA, Intel or any project named here.
