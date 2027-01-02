# Console match

For benchmarks and for comparing builds. It sets the game as the Xbox Series X has it, without upscaling, frame generation or a frame limit. It is no quality level: High has more than the console in some settings, such as reflections and far textures.

## How to make a result that compares

1. Close the game. On **Graphics → Quality** press **Set Console match**. In BUNT Classic it is on the **Graphics** page. Your own settings are saved first.
2. Pick the resolution under **Display**. It is the one choice that is yours, so name it beside the result.
3. Press F10 in the game and set back what you changed there and the launcher does not have. The text in step 5 names it.
4. Start the game, let it prepare its shaders, and measure.
5. Press **Copy test info** and paste it beside the result. Only results with `Console match: yes` at the same resolution compare.
6. Change one setting if that is what you test. It stays on, nothing else changes with it, and the text names the change.
7. **Back to my settings** brings back all of your settings, with mods and Advanced switches. It works after a restart, after an update and from either launcher.

## What it sets

| | |
|---|---|
| Detail | Console profile Series X, and every row of the levels at the console's value. Texture sharpness as on the console. Grass and volumetrics are left to the game: both had no effect that we could find, and no row sets them any more |
| Effects | Motion blur, vignette, depth of field and heat haze on. Speckle filter off, exposure at 0, lens effects as the game has them, standard field of view, all people and traffic |
| Speed | Upscaler off, anti-aliasing of the game, no frame limit, V-Sync, Anti-Lag 2, frame generation or frame warp. Shaders are prepared completely: Smooth leaves out what has no shader yet |
| What others add | The mods folder, the VISE menu, multiplayer, neural rendering and Advanced switches are off |

No file in the `mods` folder is moved or deleted. VISE loads from the engine's folder by its name, so BUNT takes its copy and the plugins it put there out for the start, as its own switch does, and puts them back later. The packages and all settings stay. If a mod is in the game that a save needs, BUNT asks before it starts without it.

The console's values come from the table of [activity.wtf](https://activity.wtf/method). Nobody has checked them against a console here.

## What stays different from the console

These stay as BUNT has them. They are the same for everyone with the same graphics card and version, apart from those marked.

- **Fixes:** dynamic weather and rain, which Console match turns on, the guards against crashes of the graphics driver, and textures of roads that are read as with the softer setting.
- **Memory.** *Depends on the PC:* with little free video memory BUNT lowers textures for a while. Cards with 8 GB and less also get smaller pools for textures, and those with less than 8 GB can lose detail often.
- **Shaders:** BUNT replaces some of the game's shaders with faster ones that are made to give the same picture. On an RX 9000 rays end after 4,095 steps, so a very long one can miss.
- **Textures** are always the full ones. Full-size reflections and sharpening after the upscaler are off. For these three the table has no value.
- **Limits** for the menu, loading and the background stay, 60 and 30 FPS by default. They do not count in play.
- **HDR, the window and the FPS display** stay as you have them.
- **RX 6000:** under load BUNT draws some surfaces at half the resolution. Console match turns that off (`JAXE_VRS=0`).
- **Of this PC:** *Older graphics cards*, *Generic GPU profile*, *Hardware support*, HDR and the window stay as they are. Where one is not as BUNT comes, Copy test info names it under "Also set".
- **Start Benchmark Preset** is a test of its own with fixed settings, and turns depth of field off for its camera. Compare its results only with each other.

## Copy test info

English text with the version, the commit when the package names it, the first digits of the engine's SHA-256, graphics card, driver, processor, memory, resolution, screen and console. The last line is `Console match: yes`, or `no` with each setting that differs, such as `no: Reflections medium instead of low; Mods are on`. It also names what the launcher does not show: a choice from F10 that it has no row for or has not taken over yet, and `JAXE_*` variables of Windows that reach the engine. Folders in Advanced switches are left out.
