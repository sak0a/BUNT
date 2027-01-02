<h1 align="center">
  <img src="docs/bunt-header.webp" alt="BUNT" width="1200">
</h1>

<p align="center">
  A Windows build of <a href="https://github.com/JaxeMaster/Jaxe">BUNT</a>, an Xbox Series compatibility layer, tuned for AMD Radeon graphics cards.<br>
  <strong>BUNT is new, and it was measured on one PC only. Expect bugs. You need your own copy of the game.</strong>
</p>

<p align="center">
  <strong><a href="https://github.com/sak0a/BUNT/releases">Download</a></strong> ·
  <a href="#first-start">First start</a> ·
  <a href="#known-limits">Known limits</a> ·
  <a href="#troubleshooting">Help</a> ·
  <a href="https://github.com/sak0a/BUNT/issues">Report a problem</a>
</p>

## Play in five steps

1. Check [what you need](#what-you-need).
2. Download **`BUNT-Setup-v*.exe`** from [BUNT’s releases](https://github.com/sak0a/BUNT/releases). It has everything: launcher, engine, shaders and the optional multiplayer files.
3. Run it and pick a new, empty folder. The suggested one, `%LOCALAPPDATA%\Programs\BUNT`, is fine. [Windows may warn](#if-windows-warns-about-setup), because BUNT is not signed.
4. Open **BUNT** from the desktop or Start menu. Click **Choose game folder** and pick the one with `MicrosoftGame.Config` and the game’s `.exe`.
5. Leave **Quality** on **Auto** and press **Play**. The [first start](#first-start) is long. Let it finish.

![Arranging the Play page of BUNT.exe](docs/bunt-play.png)

<p align="center"><sub>Preview with sample data, not a measurement.</sub></p>

<p align="center">
  <a href="#bunt-and-jaxe">BUNT and Jaxe</a> ·
  <a href="#controls">Controls</a> ·
  <a href="#launcher-settings">Settings</a> ·
  <a href="#benchmark-a-favorite-spot">Benchmarks</a> ·
  <a href="#neural-rendering">Neural</a> ·
  <a href="#shaders">Shaders</a> ·
  <a href="#mods-and-multiplayer">Mods</a> ·
  <a href="#performance-and-stutters">Performance</a> ·
  <a href="#saves-and-backups">Saves</a> ·
  <a href="#updates">Updates</a> ·
  <a href="#building-from-source">Building</a>
</p>

## What you need

| | |
| --- | --- |
| **Game** | Your own copy. BUNT does not include it. Some fixes only work with game version 1.0.2.1. |
| **Windows** | Windows 10 or 11, 64-bit, with current updates. Direct uploads to the graphics card need Windows 11 24H2 or newer. For Linux see [Jaxe for Linux](https://github.com/JaxeMaster/Jaxe/tree/linux/linux#readme). |
| **Graphics card** | A DirectX 12 card with 8 GB of video memory or more and a current driver. BUNT is made for Radeon RX 6000, RX 7000 and RX 9000. See [older cards](docs/legacy-gpu.md) for what else can work. |
| **Memory** | 16 GB or more. |
| **WebView2** | The launcher’s window needs Microsoft Edge WebView2. Windows 11 has it. Without it BUNT says so, opens Microsoft’s page for the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) if you want it, and can start the game with your saved settings meanwhile. |
| **Disk space** | At least 20 GB free on the drive with `%LOCALAPPDATA%`, usually C:. See [the cache](#the-cache-grows-while-you-play). |
| **Folder** | One you can write to, outside OneDrive and outside the game folder. Windows often keeps Desktop and Documents in OneDrive, which would upload settings, logs and updates all the time. |

### If Windows warns about Setup

BUNT is not signed yet. Windows SmartScreen can show a blue window, **Windows protected your PC**, for Setup or for `BUNT.exe`.

1. Compare the checksum first. Open PowerShell in your download folder and run `Get-FileHash .\BUNT-Setup-v*.exe`. The result must be the same as the row for that file in the release’s `SHA256SUMS.txt`. Upper and lower case do not matter.
2. Only if both are the same, choose **More info → Run anyway**.
3. If they differ, or Windows or your antivirus names a threat, do not open the file. Leave it blocked and [report it](https://github.com/sak0a/BUNT/issues) with the version, the exact detection name and the filename, without personal paths. If Windows blocked an optional mod, include its name and version too.

Never switch your antivirus, SmartScreen or Smart App Control off for BUNT. With **Smart App Control** on, Windows 11 can block unsigned programs without a way around. BUNT does not run on such a PC for now.

## First start

**The first start takes much longer than later ones**, also if you had Jaxe before. BUNT prepares the game’s shaders for your card once. On a Ryzen 7 9800X3D with an RX 9070 XT that took about 14 minutes. Updates of BUNT or of the graphics driver can repeat a part of it.

1. Press **Play**. A display shows how far the preparation is. Let it finish.
2. **Shaders → Compile Shaders** does the same work without the game, for example after an update. It needs a start of the game before: until then it says that there is nothing to prepare yet.
3. Expect hitches and objects that appear late whenever you reach something new. They get fewer on later visits.
4. Leave **Quality** on **Auto** until the game runs. Then pick a level, or change one thing at a time. **F10** opens the settings in the game, **F1** shows the frame rate.

If the game closes by itself or never shows a picture, look at [Troubleshooting](#troubleshooting) or [report it](#report-a-bug).

### The cache grows while you play

Shaders, pipelines and decoded game data are kept in `%LOCALAPPDATA%\BUNT\cache` so that later visits load faster. The one in Jaxe’s folder, which earlier versions of BUNT used, [moves there](#the-cache-moves). The decoded data had 9 GB on one PC after long play and may take up to 264 GiB. It stops growing while the drive has less than 4 GiB free. The **Shaders** page shows the size. To keep it small:

- Move the whole cache to another drive with **Shaders → Shader Cache Folder**, with the game closed.
- Or set a limit in **System → Diagnostics → Advanced switches**, for example `BUNT_DSTORAGE_CACHE_GB=20` for 20 GiB. Up to 8 GiB of other data come on top. A lower limit does not remove what is already there. **Shaders → Cache Storage** moves it to the Recycle Bin.

## BUNT and Jaxe

BUNT has the engine of [Jaxe](https://github.com/JaxeMaster/Jaxe) with nearly everything from its `main` branch up to 1 January 2027 (`2e3feb74`), and changes of its own. Since January 2027 everything in it is called BUNT. [What that changes for you](#everything-is-called-bunt) is below.

| In BUNT | What it does |
| --- | --- |
| **Fewer stalls** | Three causes of stalls while driving are gone. The game no longer waits for the graphics card to copy small textures back, textures that go out of use are freed in parts, and small upload memory is kept. The last one needs a PC with more than 24 GB of memory. |
| **Fixes** | Guards for 17 places where the game itself can crash or hang, and corrections of shadows, light and flicker near the camera. The game fixes only work with game version 1.0.2.1. |
| **Careful defaults** | What Jaxe turned on without a measurement for these cards stays off until it is measured. You can turn it on in **Advanced switches** ([list](docs/runtime-switches.md)). |
| **Record of freezes** | The log notes each freeze, with its cause where it is known. |
| **BUNT.exe** | A launcher window of its own with themes, a Glass look with 10 photo backgrounds, layouts for the Play page and a history of your benchmarks. |
| **Own updates and reports** | Updates come from BUNT’s releases. Send feedback from the launcher or report an issue on [BUNT’s GitHub](https://github.com/sak0a/BUNT/issues). |

Not taken from Jaxe: its experimental Vulkan driver (RADV), switching the save profile while playing, its changes to the game's mission scripts (on in Jaxe's single player, and progress made with them stays in the save), and three newer third-party files whose origin was not checked here.

### Measured against Jaxe, on one PC

With [VIrage](https://github.com/VIrage-bench/VIrage) v1.1.1, a benchmark that is neither ours nor Jaxe's. It flies a fixed route of seven passes in ten minutes, by day and by night. Two runs of each version, all 42 passes valid.

Radeon RX 9070 XT, Ryzen 7 9800X3D, 1920 × 1080 at native scale, ray tracing on, no frame generation and no frame limit, shaders prepared.

| Whole route, average of two runs | BUNT now | BUNT 2026.12.31.3 | Jaxe v2026.12.30.1 |
| --- | ---: | ---: | ---: |
| Frames per second | 66.6 | **66.8** | 64.0 |
| Frames over 25 ms in a run | **19.5** | 76 | 353 |
| Frames over 33 ms in a run | **0** | 1.5 | 14 |
| 99 % of the frames are faster than | **20.6 ms** | 20.8 ms | 24.7 ms |
| 99.9 % of the frames are faster than | **23.6 ms** | 27.4 ms | 31.1 ms |

<details>
<summary>Each pass, and what was set the same</summary>

BUNT now / BUNT 2026.12.31.3 / Jaxe:

| Pass | FPS | 99 % faster than, ms | Frames over 25 ms |
| --- | ---: | ---: | ---: |
| Abismo Key | 83.9 / **85.4** / 83.2 | 15.0 / **13.4** / 13.9 | 0 / 0 / 0 |
| Downtown | **67.5** / 67.1 / 65.7 | **17.5** / 17.8 / 18.1 | **0** / 9.5 / 11 |
| Atlantic Coast | 71.2 / **71.3** / 70.3 | 15.6 / **15.5** / 16.0 | 0 / 0 / 0 |
| Port Gellhorn | 68.3 / **68.5** / 66.7 | 16.4 / **16.3** / 17.1 | **0.5** / 3 / 3 |
| Jason House | 70.4 / **70.6** / 68.7 | **17.4** / 17.5 / 17.9 | **0** / 2 / 0.5 |
| Drive at 150 km/h | 62.3 / **62.5** / 59.2 | **20.8** / 21.0 / 24.5 | **5.5** / 36.5 / 98 |
| Drive at 220 km/h | 61.1 / 61.1 / 56.9 | **22.3** / 22.6 / 27.8 | **13.5** / 24.5 / 240.5 |

- **The days differ.** BUNT now was measured on 1 January 2027, the other two on 31 December 2026 in the order BUNT, Jaxe, Jaxe, BUNT.
- The figures of the whole route are worked out from all frames of a run, so they are not the mean of the seven passes.
- All had the same settings in the game (Series X profile, shadows High), FSR at native scale as anti-aliasing, no mods and all frame limits off.
- **Fog was at 75 % in all,** as Jaxe ships it. BUNT leaves it to the game, which was faster on our own drive.
- **The vignette was off in BUNT now,** as the earlier BUNT left it out. New installations have it on.
- Abismo Key was slower in both scored runs, with a dip of ten seconds in the same place. A third run that was not scored did not have it. The cause is not proven.
- The version measured differs from the one released after it only in how saves and crash reports are written and in what the launcher sets on a first start.

</details>

**One PC and a few runs are no promise for yours.** Other cards were not measured, and Jaxe has released newer versions since. The engine of BUNT 2026.12.31.4 and 2026.12.31.5 is built from the same source as that of 2026.12.31.3.

**Shorter shaders on an RX 9000,** newer than the table above. Eleven of the game's programs run in a shorter form there, which is meant to give the same picture. On the same PC at 2560 × 1440 and native scale, one drive of our own went from 57.14 and 56.99 to 59.13 and 59.22 frames per second. That is one card and one drive. Other cards keep what they had. [What they are, and how to turn them off](docs/measured-shaders.md)

## Known limits

- **Short hitches remain.** On the route above BUNT has some 20 frames over 25 ms in ten minutes, nearly all of them at 150 and 220 km/h.
- **BUNT used more video memory than Jaxe** up to 2027.01.01.1, 0.6 to 0.8 GiB on that PC, seen on our own test drive. Newer versions let render targets share memory on a Radeon with 16 GB or more too, which took 0.7 GiB off the peak there at 1080p. Smaller cards did so already. The two have not been compared again. Nobody has tried BUNT on a card with 8 GB yet.
- **RX 400, RX 500, RX 5000 and older cards prepare all shaders again** after most updates. Newer cards mostly keep theirs.
- **Native 4K** can run out of video memory. Start at 1080p or 1440p.
- **Native Mochi**, a way to run neural rendering, is not in BUNT.exe. GitHub blocks its download.
- **The programs are not signed,** so Windows warns about them.
- **Fixes for the game** compare its code first and do nothing on another game version.

## What you can do with it

| Try this | Where to start |
| --- | --- |
| **Tune the game for your PC** | Pick a [quality level](#quality-levels): High has each of its settings at least where the Xbox Series X has it. Adjust [field of view, ultrawide output, HDR and ray-traced shadows](#launcher-settings). |
| **Choose how frames are rendered** | Use FSR or XeSS upscaling, combine frame generation with frame warp or try [neural rendering](#neural-rendering) on supported hardware. |
| **Switch from driving to screenshots** | Name up to three [picture presets](#in-game-settings), load one with your controller and press **Print Screen** for a full-resolution PNG. |
| **Benchmark a road you know** | [Bookmark a scene](#benchmark-a-favorite-spot) and send the next automated run through that area. Keep a local history of routes, results, playtime and unlocks. |
| **Start another playthrough** | [Create an empty save profile or copy your progress](#saves-and-backups) before a big decision. Each profile has its own backups. |
| **Bring your setup to another PC** | [Transfer your presets, HUD layout, controls and mod order](#move-to-another-pc). Export story progress separately. |
| **Play with mods or friends** | Set [mod load order and dependencies](#mods-and-multiplayer), add a custom radio station or join a FasterMP server. |
| **Track down a hitch** | Arrange the [performance overlay](#performance-and-stutters), watch VRAM and streaming history, and mark the moment a hitch happens for the log. |

> [!NOTE]

## Controls

### In-game settings

Press **F10** on the keyboard or press **View + Menu** on a controller. Use **Tab** or the bumpers to change pages, the arrows or D-pad to move, **Enter** or **A** to confirm and **Esc** or **B** to go back.

**LB + RB + View** opens **Quick** directly. Load a saved picture preset, [bookmark a scene](#benchmark-a-favorite-spot) or check your session and lifetime playtime. Quick also shows the achievement IDs the game has reported locally. These records stay on this PC.

<details>
<summary>Save labels, camera controls, picture presets and HUD layout</summary>

- **Label a save slot.** When native labels are available, highlight a manual save in **Load** and press **F2**. This works by default. Check the slot ID and title, then type up to 16 letters, numbers, spaces or underscores. **Enter** saves the label, **Esc** cancels, and saving an empty label clears it. Reopen Load to see the name alongside the mission title. Labels follow the slot across overwrites. BUNT keeps them in `slot-labels.ini` beside `settings.ini`. To turn off native labels, set `BUNT_NATIVE_SAVE_LABELS=0` and restart. You can still use **F10 → Controls → Save slot labels**, press **Enter**, select a slot with the arrows and press **F2**.
- **Adjust the field of view.** In **Picture → Camera field of view**, drag the bar or press **Enter** and use the arrows. **Enter** saves and **Esc** cancels. The range is 0.80× to 2.00× in 0.05× steps. For live preview where supported, start the game with an explicit scale such as 1.00×. **Delete** outside edit mode restores the ultrawide default.
- **Quit from the pause menu.** Choose **Quit to Desktop** in place of Store. Release the selection button, then press **Enter** or **A** to quit, or **Esc** or **B** to stay. Set `BUNT_STORE_QUIT=0` to keep Store.
- **Save a look.** Set up the **Picture** page, then open **Controls → Graphics profiles** and save to one of three slots. Highlight a saved slot, press **F2** to name it and **Enter** to confirm. Try a preset for driving and another for screenshots. Saving over a slot keeps its name.
- **Arrange the overlay.** Under **HUD**, select a readout. Use **Ctrl+arrows** to move it in 5% steps, **Ctrl+plus/minus** to resize it from 50% to 200% and **Ctrl+Home** to dock it. The full and compact panels remember the layout in `hud.ini`. The strip and FPS-only modes have fixed layouts.
- **Find a setting.** Press **Ctrl+F**, type a word or setting key and press **F3** for the next match. **Enter** ends the search on that row. **Ctrl+Backspace** asks to reset the current page. **Esc** cancels. Searches and preset names accept up to 16 Latin letters, digits, spaces or underscores.
- **Undo one change.** On **Picture** and **Untested**, press **Delete** to return the highlighted setting to its default. The card beside the list explains the setting, when it applies and its default.
- **Prefer solid panels?** The menu and the F1 panels are frosted glass over the game. Set `BUNT_OVERLAY_GLASS=0` to draw them solid.

</details>

### Keyboard shortcuts

In the launcher, <kbd>Ctrl</kbd> + <kbd>F</kbd> searches all settings and <kbd>F5</kbd> starts the game.

In **System → Diagnostics → Advanced switches**, open the switch list and type part of a name or description to filter it. **Copy Extra** copies your full set of manual overrides even when the list is filtered. Paste it back into the field to restore it. Keep this text private if it contains local paths or other sensitive values. Automatic settings and the internal input script are excluded.

| Default key | In the game |
| --- | --- |
| <kbd>F10</kbd> | Open the in-game settings, including Quick, Picture, HUD and Controls. |
| <kbd>F1</kbd> | Cycle through full stats, compact stats, the one-line strip, transparent FPS and hidden. |
| <kbd>Ctrl</kbd> + <kbd>F1</kbd> | Mark a problem in the run log, even with the performance panel hidden. |
| <kbd>Shift</kbd> + <kbd>2</kbd> | Copy the current frame to the clipboard, including visible panels. |
| <kbd>Print Screen</kbd> | Save a full-resolution PNG to `screenshots` in the launcher directory. Enabled by default while the game has focus. Set `BUNT_SCREENSHOTS` to choose another folder. Photos saved in Photo Mode go there too. |
| <kbd>V</kbd> | Cycle camera distances. Tap once in first person to return to third person. |
| <kbd>F8</kbd> | With native mouse controls, cycle driving camera auto-centering through Auto, Off and On. The new mode appears for two seconds. |
| <kbd>F11</kbd> | Toggle mouse capture. |
| <kbd>Alt</kbd> + <kbd>Enter</kbd> | Switch between windowed and fullscreen. |
| <kbd>Insert</kbd> | Open VISE in single-player. [Custom bindings](#mods-and-multiplayer) take priority. |
| <kbd>F5</kbd> | Request a story autosave with [Quicksave](#mods-and-multiplayer). |
| <kbd>F6</kbd> | Reload the active story slot. Unsaved progress is lost. |
| <kbd>F7</kbd> | Open the FasterMP server browser in free roam. |
| <kbd>F12</kbd> | Open the managed Kerosene menu with its default binding. |
| <kbd>Home</kbd> | Open the AMD-NR or OptiScaler menu when active. |

**F10 → Picture → First-person view** shows the current camera. Open the row to edit the saved choice. Confirm **Off** or **Default (Off)** to leave first person, even if that choice was already saved. If a mod keeps forcing first person, turn it off in the mod too.

**F10 → Picture → Camera** lets you set separate fields of view on foot, in vehicles and in first person. First person takes precedence in a vehicle. Leave a slider on Auto to inherit the global field of view. If the menu shows a restart is needed, save your choice and restart once to enable live preview. Drag or use the arrow keys, press Enter to save or Esc to cancel.

**Vehicle camera height** adjusts the third-person view from −0.30 to +0.50 m. Return to zero if the view clips through a roof. Built-in ultrawide output keeps the vertical field of view stable. If you previously halved `fov_scale` in `uw-options.ini` for 32:9, remove that workaround to check the new framing.

**F10 → Controls → Vehicle auto-center** sets how the driving camera follows turns. Auto ignores small idle mouse movements and resumes native follow after 1.5 seconds by default. Change **Vehicle follow delay** under **Picture → Camera** from 0 to 3 seconds. On leaves follow to the game. Off keeps manual control.

### Controllers and key bindings

Open **DualSense** to adjust adaptive triggers, light bar,
haptics, speaker, L2 gyro aim and touchpad gestures. Connect a DualSense or
DualSense Edge before launch or set **Native input** to **On** for hot-plugging.
Use USB for audio haptics by default. **Bluetooth audio** is experimental and
off by default. See the [DualSense guide](docs/dualsense.md) for setup,
swipe bindings and connection checks.

Under **Controls**, choose **Auto** to mix mouse, keyboard and controller, or select **Steam Controller Support**. Set **Button icons** to Keyboard, PlayStation or Xbox. Adjust layout, vibration and dead zones in **F10 → Pad**.

Leave **F10 → Controls → Menu & map mouse** on to hover and click in menus and to drag and zoom the map. The Windows pointer hides while the map reticle follows your mouse and returns when you go back to the pause menu.

For Steam Link, run Steam and select **Steam Controller Support**. Look for **Game Controls** in the touch layout editor. If you only see **Spacewar Ship Controls**, check the same run’s `.log.err` for `requested GameControls`, missing actions or `trying SDL/XInput`. The request shows what BUNT asked Steam to activate. The phone may still show a different layout.

If a mission uses driving controls when you need to shoot on foot, open **F10 → Controls** and bind **On-foot controls (hold)** to an unused key. Hold it to aim and fire with your on-foot bindings. Release it to drive again. This only changes keyboard and mouse controls in a driver seat. It starts unbound. Before switching to an older build, clear it with Delete while rebinding so the older build can read `bindings.ini`.

For the mechanic's rev gauge, hold **W** to start the engine. Once the gauge appears, use **W** (throttle) to raise the revs and **S** (brake) to lower them. Tap for a small step or hold for a gradual change. Release both keys to keep the current level. The prompt shows your bound keys.

For ordinary driving, hold the letter **O** for half throttle. While holding **O**, tap **9** to lower the throttle or **0** to raise it by two percentage points. Hold either number for a gradual change. Release the number to keep the current pressure. Pressing **O** again starts at 50%. **W** alone gives full throttle. You can rebind these keys under **F10 → Controls → Light RT**.

In the door snap gun, in the garage door, safe and truck trunk break-ins and when starting a car without its key, the mouse steers the puzzle's stick by itself, with no key held. The prompt shows a mouse in place of the keys. WASD still works in the snap gun, and holding the **Mouse -> Right stick** key (Alt by default) still works in the others. When hacking a car takes both sticks, WASD moves the left one and the mouse the right one. This follows the game's own controls and is not a setting.

BUNT keeps up to eight short keyboard presses for 100 ms so a tap between input polls can still reach the game. A held key keeps its usual behavior. Switching focus clears the pending taps. System shortcuts, modifiers and function keys use their regular input path.

In **F10 → Controls**, highlight an action to see which other actions share its keys. The hints skip intentional default overlaps and separate driving and aircraft contexts. Press **Home** before entering rebind mode to restore just the highlighted action.

Use **Controls → Export Bindings** to create a portable `.ini` file. With the game closed, **Import Bindings** checks the file and backs up the active controls beside the original before replacing them. The same operations are available from the launcher folder with `.\bin\bunt-engine.exe bindings controls.ini` and `.\bin\bunt-engine.exe bindings --import controls.ini`. The active file follows `BUNT_MNK_BINDINGS`, then an existing `bindings.ini` beside the engine, then `%LOCALAPPDATA%\BUNT\bindings.ini`.

## Launcher settings

| Page | What you can change |
| --- | --- |
| **Play** | Pick the [quality](#quality-levels), resolution, upscaler and frame rate. Choose a layout, compare runs, view benchmark history and save up to five game setups. |
| **Graphics** | Everything about the picture, in five parts: **Quality**, **Display** (resolution, ultrawide output, camera FOV, HDR, V-Sync, frame caps), **Upscaling** (upscaler, TAA, [frame generation](#launcher-settings)), **Detail** (each setting of a level, streets, weather, camera, [lens effects](docs/lighting/lens-effects.md)) and **Expert** (console profile, memory, engine, shaders). |
| **Neural Rendering** | Turn on [AMD-NR](#neural-rendering) and manage its optional components. |
| **Frame warp** | Update camera turns just before display while keeping the HUD still. Enable **With frame generation** to combine the two. |
| **Controls** | Mix keyboard, mouse and controller input, switch button icons or enable Steam Controller Support. |
| **Mods** | Configure VISE, Kerosene, the mods folder and [FasterMP](#mods-and-multiplayer). |
| **Saves** | Switch save profiles, import saves and manage backups. |
| **Shaders** | Compile shaders, repair pipelines and manage caches. |
| **Customization** | Choose a look, theme, background photo, language and UI scale. Save, import or export [Play layouts](launcher/README.md#customize-play). |
| **System** | [Move your setup](#move-to-another-pc), configure startup and [automatic hardware support](docs/hardware-support.md), manage dependencies and reset settings. |
| **Support & Updates** | Collect logs, check for updates or switch versions. |
| **Fixes** | Try [Radeon flicker protection](#testing-radeon-lighting-and-shadow-flicker) for one game before saving a change. |
| **Changelog** | Read about launcher changes. |

### Quality levels

**Quality** sets how good the picture is, and a level is the same on every graphics card. So "High at 1440p" can be compared between a Radeon and a GeForce.

| Level | For |
|---|---|
| **Auto** | The default: BUNT picks for your PC, and says which level that comes closest to |
| **Low**, **Medium** | Cards with little memory, and cards with about 8 GB |
| **High** | Each setting of the level at least where the Xbox Series X has it. Texture sharpness, motion blur, depth of field and heat haze are no part of a level: by default textures are one step softer than on the console, and the three effects are off |
| **Ultra** | Every setting as high as it makes the picture better. Two stay lower on purpose, and the launcher says why |

A level sets textures, distances, shadows, reflections, ray tracing and effects. It never changes resolution, upscaler, frame rate or frame generation. The bars under the levels show how far each setting goes, and below them stands what is lower than its maximum. Change a setting yourself and the level becomes **Custom**. **Back to High** takes your changes back. A small console marks the value the Xbox Series X uses.

**Console match** under the levels is for benchmarks and for comparing builds, and nothing else. One press sets the game as the Xbox Series X has it, without upscaling, frame generation or a frame limit, and without mods. Your own settings are saved first, and **Back to my settings** brings them back. Pick your resolution yourself and say which. **Copy test info** puts version, graphics card, driver, resolution and one line on the clipboard: `Console match: yes`, or `no` with what differs. Only results with `yes` at the same resolution compare. [What stays different from the console](docs/console-match.md).

What your graphics card needs, such as fixes and memory limits, is found without a question and is no part of the level. Where a card cannot take a step, the setting says why.

**System** has the game folder, this PC’s hardware and **Detect best settings**. **Graphics → Quality** can tune settings toward a target frame rate. **Play → Start Benchmark Preset** runs a [benchmark](#benchmark-a-favorite-spot). **Detect now** asks before resetting overrides. Save your current setup first if you want to compare.

**Play → Saved setups** stores up to five launcher configurations. Use them to switch several options together before launch. The three **F10** presets cover the **Picture** page and can be loaded while playing.

To name a saved setup, double-click its label under **Play → Saved setups** or tab to the label and press **F2**. Press **Enter** to save or **Esc** to cancel. Saving new settings to that slot keeps the name. Clear the name to bring back the numbered label.

### Display and lighting

- **Match the desktop.** Choose **Customization → Theme → Windows** to follow your Windows light or dark setting. In-game overlays stay dark.
- **Leave room for variable refresh.** This is off in BUNT. Set `BUNT_VRR_HZ=auto` in **System → Diagnostics → Advanced switches** and restart to stay 3 FPS below the refresh rate of a FreeSync or G-SYNC display. A 144 Hz display then gets a 141 FPS ceiling, a 60 Hz display 57. V-Sync, frame generation and drive benchmarks bypass it.
- **Try contact lighting.** Starting with ray tracing off selects Medium contact lighting. Set `BUNT_NO_RT_LIGHTING` to `low`, `high` or `0` for the previous lighting and restart.

Under **System → Window**, **Fullscreen** and **Borderless** both cover the monitor without changing its display mode. Choose **Windowed** for a framed window. Press **Alt+Enter** to switch back and forth.

**Graphics → Resolution** sets the game's output size. The game can still supply a 4K interface layer. BUNT normally limits the combined picture to the monitor size and scales it to the window. On a monitor that is not 16:9 the picture sits in the middle with black beside it. Where the window covers the monitor it is scaled once at most. Windows still stretches it as well in a window, with **Borderless (No Signal fix)**, with XeSS frame generation and with **FSR 2x** where AMD's driver paces it, which is the default on an RX 9000. Nobody has compared it on a screen yet. Set `BUNT_PRESENT_MIDDLE=0` in Advanced switches and restart for the earlier output everywhere. A 4K buffer in a log alone doesn't tell you the resolution of the 3D scene.

Under **Graphics → Frame rate**, set separate caps for gameplay, pause menus, loading screens and background play. Pause and loading each default to **60 FPS**. Choose **Off** to follow the gameplay cap. Loading covers preload and the wait for the local player where supported. A stricter background limit still applies.

Where supported, open **Graphics → Detail → Lighting and shadows**. Set **Shadow distance** to **Low** to shorten distant shadows, or limit **Sun cascades** to **1**, **2** or **3**. Each setting defaults to **Auto**, which keeps the game’s value. Restart to apply changes.

### Launch profiles and recovery

**Graphics → Expert → Automatic size and frame rate** says what **Auto** goes by. It starts on **By monitor**. Choose **By graphics card** to let the card and its memory decide the resolution, detail and frame cap. You can switch back at any time. Both keep what you picked yourself. In `bunt.ini` the two are called `Classic` and `Updated`.

**Auto** and **By level** let BUNT choose the value of a setting, and show it beside the word. Point at a setting to see its value under **Now** in the help panel, or in the tooltip if the panel is hidden. For example, Sun shadows can show **Medium** while Texture streaming shows **Low**. In the file `bunt.ini` and in the other languages this choice is called **Profile**. **Game default** means the game chooses that value.

Saved setups and exported settings remember this choice. Older saved setups and complete exports load with **Classic** and with **Quality** on **Auto**, so their picture stays what it was. Picking a card under **Graphics → Expert**, which is there only for a card BUNT does not know, resets settings that offer **Auto**. Hardware fixes still follow the detected GPU. Keep a copy under **Play → Saved setups** or use **System → Export Settings** and **Import Settings**.

- **Play → Preview Launch** shows the resolved command, game hash, save profile, settings and engine switches. Review which advanced values were applied or overridden. Setup, including package checks, happens before this preview. Cancel to leave the game settings file unchanged and skip launch. For an estimate before device and package checks, run `.\BUNT.exe -NoGui -PreviewLaunch | Set-Content plan.txt` in PowerShell.
- **Play → Resume Previous Launch** previews the last regular Play choices for one run with a separate in-game settings file. It keeps your current choices and checks the game, engine, GPU, cache, save profile and advanced overrides. If those changed, use Play again. This restores settings only. Your progress comes from the active save.
- **Recover after a failed launch.** Leave the launcher open during Play. If a new setup fails before reaching gameplay, BUNT can offer the last working graphics settings for one launch. Your normal choices stay saved. [How recovery works](#launch-recovery)

**System → Startup screens** keeps your existing **Intro videos** choice. Choose **Skip** to bypass the movies and, on a fresh profile, the setup menu, photosensitivity warning, privacy notices and terms. You still select your account. Choose **Play** for the game's normal startup.

With the current engine, **Skip** reads missing `Player` and `SettingsProfileSettings` data from `bench\save` in the full release. These read-only defaults work without story progress. Your own profile files take precedence, and the game writes changes to your save folder. If the defaults are missing, the game handles first-time setup normally.

<details>
<summary><strong>Detect, tune or benchmark?</strong></summary>

| Choice | What happens |
| --- | --- |
| **System → Detect now** | Asks for confirmation before applying **Updated** and resetting graphics and detail overrides, including the frame cap, TAA, upscaling and frame generation. Cancel to leave your setup alone. |
| **Graphics → Quality → Run tune** | Loads your save at 1080p with FSR and frame generation off. Tune starts at your selected render scale and compares median gameplay FPS with the target. It skips duplicate settings and keeps the first result that reaches the target, or the fastest one if none do. Your frame generation choice is restored. Leave the controls alone until the result appears. If a step has too few gameplay readings, Tune stops and keeps your launcher settings. Load your save once in normal Play before retrying. The result names the report in `logs/tune-*.txt` and the game log for each step. |
| **Play → Start Benchmark Preset** | Runs one lap along the standard route or through a [bookmarked scene](#benchmark-a-favorite-spot) with fixed settings, closes the game and writes `logs\bench-<timestamp>\result.txt`. Your normal settings stay in place. |

**How does Updated choose?** It uses lighter detail below 10 GB of video memory or 15 GB of system RAM, on selected mobile GPUs, and when memory is unknown. Output is normally 1080p. It drops to 936p or 720p on smaller screens and goes up to 1440p with at least 16 GB of VRAM on the higher detail tier. The frame cap is 40 FPS below 12 logical processors and 60 otherwise.

**Auto** and **FSR** use stock FSR even when an Exact pack is installed. For offline play, choose [INT8 Exact, FP8 Exact or NoExcuse-SR](docs/native-fsr-exact.md) under **Graphics → Upscaling → Upscaler** and restart. Each requires a separate compatible installation. Choose **FSR** and restart to switch back.

At 1080p on a 1080p desktop, an 8 GB RX 7600 and a 12 GB RX 7700 XT both use FSR Quality. A wider desktop can lower the scale on the lighter tier. Choose a specific **Resolution** or **Upscale quality** under **Graphics** to override it. New automatic selections follow the hardware on restart. Manual settings and changes made in F10 stay in place. If an earlier launcher saved a fixed resolution, set **Resolution → Profile** to let the launcher choose that value again.

On Ryzen PCs with 8–16 logical processors, the current engine starts with CPU balancing enabled. To compare it with the original settings, leave **Shader build threads** on **Auto**, clear **Advanced switches** and run the standard benchmark twice under the same conditions. The launcher [compares both laps](docs/cpu.md) and remembers the result.

</details>

<details>
<summary><strong>Try DittoSR (experimental)</strong></summary>

For offline play, BUNT can request [Vancete’s DittoSR 0.7.1](https://github.com/Vancete/DittoSR/releases/tag/v0.7.1) through the bundled OptiScaler. **Auto** still uses FSR.

1. Close the game. From `DittoSR.zip`, copy only `DittoSR\build\amd_fidelityfx_dx12.dll` into `bin\OptiScaler\custom\DittoSR\ffx\` under BUNT. Create the folders if needed. Leave the AMD files in `bin\fsr` alone.
2. Select **Graphics → Upscaling → Upscaler → DittoSR (Experimental)** and choose **Upscale quality**. Start with frame generation off. Press **Play**, then **Home** to check the selected provider. You can enable the DittoSR indicator in its **F7** menu.
3. To switch back, choose **FSR** and restart the game. BUNT remembers your FSR version and leaves the separately installed DLL in place.

BUNT checks the DLL against the 0.7.1 release. A missing, different or extra DLL in that folder falls back to regular FSR 3.1. Manual OptiScaler installations, OptiScaler frame generation and AMD-NR take priority. The launcher skips DittoSR in multiplayer and benchmarks.

</details>

<details>
<summary><strong>VRAM, Radeon profiles and lighting</strong></summary>

- The current engine starts GPU buffer heaps at **8 MiB** on all profiles. Larger requests can use 16 or 32 MiB. If you see more stutter or higher VRAM use, enter `BUNT_CARD_HEAP_MB=0` in **Advanced switches** and restart the game to restore the previous sizing. Remove the entry and restart to return to automatic sizing.
- Leave **Graphics → Expert → Memory and stability → Memory management** on **Auto** to manage texture streaming against the Windows GPU budget on discrete GPUs. Auto uses the reported VRAM capacity to choose a starting pool and adjusts detail under pressure. The expanded policy is experimental. Below 8 GB, the **Profile** card of your own Play layout offers **Series S without frame generation**. Auto keeps Series X until you choose otherwise.
- Choosing **FSR**, **FSR Lite**, **DittoSR** or **XeSS** switches incompatible **Native TAA** or **TAA Off** back to **Default**. With frame generation off, choosing either native mode last turns upscaling off.
- With **Series S** and **Upscaler → Game**, choose **1080p** to use the game's built-in FSR4. At other explicit resolutions the newest engine keeps the selected output size and uses the game's temporal upscaler. BUNT's own FSR and XeSS options remain available.
- For **PS5 Pro**, choose **Graphics → Expert → Console profile → PS5 Pro** and restart, or use `--console ps5-pro` with `bunt-engine run`. BUNT loads the game's built-in Pro graphics preset, including ray-traced sun, local and distant light shadows, while keeping the Series X hardware model.
- When you select **PS5 Pro** in the launcher, compatible desktops also get [enhanced reflections and textures](docs/graphics-trials.md#ps5-pro-detail-defaults) automatically. Leave the console on **Auto** to keep automatic console selection. To keep PS5 Pro with standard detail, set `BUNT_PRO_DETAIL=0` in Advanced variables and restart.
- Leave **Quality** on **Auto** and the settings under **Detail** too to use the Pro settings. Explicit overrides still apply. The lighter tier keeps its texture and hair memory limits. Resolution, upscaling and frame generation stay independent. Start at 1080p or 1440p because native 4K can run out of graphics memory. To switch back, choose **Auto** and restart.
- On **NVIDIA**, Play enables **Fixes → Low memory during shader setup (NVIDIA)** automatically on the current Windows engine. Below 512 MiB of remaining Windows commit, BUNT delays optional mesh pipeline builds until first use. If you see stutter or pop-in, choose **Turn off** and restart the game. **Reset** restores automatic behavior. Requested draws, offline precompilation and strict benchmarks keep their usual behavior. If you see mesh pipeline errors (`0x8007000E`), close memory-heavy apps before restarting.
- On **GTX 10 series and Vega 56/64**, [Graphics → Expert → Older graphics cards](docs/legacy-gpu.md) defaults to **Auto** for experimental mesh emulation on compatible hardware. **Experimental** also tries GTX 16 lighting, Polaris interpolation and memory or transfer tuning on eligible cards. **Off** restores the earlier behavior. Restart after switching.
- On **RX 5000**, Auto selects the experimental [RDNA 1 profile](docs/amd/rdna1.md) with Series S, FSR Performance and a streaming budget based on video memory. The current engine checks the selected adapter before enabling mesh emulation.
- The **RX 6000** profile, including Auto, requests extra tuning on a matching discrete RX 6000 under native Windows. It adjusts compute shader translation with the normal pixel guards active and skips unchanged ends of eligible staged buffer uploads. With automatic memory management, 4–8 GB cards use smaller texture blocks, 4–12 GB cards can compact static ray-tracing structures, and 16 GB cards can reserve whole ray-tracing buffers when the starting budget has enough room. The first launch can rebuild shaders. To compare the previous behavior, set `BUNT_RX6000_TUNING=0` in **Advanced switches** and restart. Remove it and restart to restore Auto.
- On **RX 6000**, leave **Engine**, **Streaming memory** and **AMD crash fix** on **Auto** for the current engine, crash guards and texture edge protection and matching replacement shaders when available. **System → Detect now** restores Auto and clears the listed shader overrides on confirmation. **Newest** uses the shaders of every other card. The older engine, **RX 6000 build**, no longer comes with BUNT. Whoever had picked it is told once and plays with Auto.
- Where supported, go to **Graphics → Detail → Lighting and shadows**. Set **Reflections** to **Ultra** for full-resolution car paint. Enable **Full-size glass reflections** and **Full-size water reflections** independently if desired. Both default to off. Restart after changing these settings. The launcher and F10 show **High** global illumination while Ultra controls it. To change it, leave Ultra and restart. Your saved GI choice returns automatically. Full size follows the internal render resolution. Glass can still lose reflected shadows. Full-size reflections may lower FPS.
- Where supported, **Graphics → Detail → Effects → Dynamic Weather Fix** checks the season during loading. If a mission or cutscene controls the sky, BUNT waits at least 15 seconds after it ends. For a late season correction, BUNT asks the game to blend toward its forecast over 45 seconds. Turn the fix off and restart to use the original weather cycle.
- **Graphics → Detail → Effects → Rain Fix** handles free-roam rain separately. It adjusts rainfall to the current weather blend and clears conflicting sunny skies on wet weather types. Use **F10 → Picture → Rain Fix override** to change it while playing. **Default** follows the launcher.
- **F10 → Untested → Volumetric raymarch quality** had no effect that we could find: on an RX 9070 XT the picture, the times and the number of draws stayed the same over several starts. The launcher has no row for it any more.
- Use **Graphics → Upscaling → Sharpening** or **F10 → Picture → Upscaler sharpening**. F10 changes carry over to the next launch unless you change the launcher slider. F10's default turns sharpening off. **Auto** restores the launcher's own value. This control applies to FSR and DLSS. XeSS and the game's own upscaler ignore it.
- Under **Graphics → Detail → Lighting & effects → Lens effects**, choose **Native**, **Soft** or **Custom** and restart the game. Adjust **F10 → Picture → Lens flare intensity** while playing. **Native** and **100%** restore the original look.
- Fog now uses less light from previous frames to reduce trails behind moving lights. On AMD, BUNT also keeps fog tile coordinates as integers to reduce gaps in low fog. Both changes are on by default where supported. To disable them, set `BUNT_FOG_FIX=0` in **System → Diagnostics → Advanced switches** and restart. Remove the entry and restart to restore the default. See [fog comparisons](docs/lighting/lens-effects.md#fog-comparisons) to try each change separately.

**Experimental FSR HUD test**

To test HUD trails with **FSR 2x** and **AMD driver** pacing, set `BUNT_FSR_FG_PROXY_HUDLESS=1` in Advanced switches and restart. This experiment supplies a copy of the scene before the HUD is drawn. Use SDR, turn frame warp off and match the picture and window sizes. It skips resized or letterboxed output, separate interface planes and exposure adjustments.

The log says **pre-UI copies ready** when allocation succeeds. The four copies use about 32 MiB at 1080p or 127 MiB at 4K for 32-bit color, plus alignment. Waiting for the presenter can affect frame times. Remove the switch and restart to restore normal pacing behavior.

See the [ReBAR guide](docs/rebar.md) for GPU memory access settings.

</details>

## Benchmark a favorite spot

If the game slows down at the same intersection every time, send the benchmark there.

1. Open **F10 → Quick** or press **LB + RB + View**. Choose **Bookmark this scene**. BUNT saves your position and marks the run log.
2. Select the location under **Replay on next bench**. You can keep up to 16 bookmarks. Selecting another location replaces the choice for the next run.
3. Exit the game and choose **Play → Start Benchmark Preset**. Once the world loads, BUNT uses the selection for one short loop through the area. Select the bookmark again to repeat it.
4. Open **Play → Benchmark History**, check `logs\bench-<timestamp>\result.txt` or reopen **Quick** in the game. A star marks a custom route. History keeps the last 32 runs that finished without a death.

With no location selected, the benchmark runs the standard lap. Both routes use the newest engine, the launcher’s benchmark preset (Series X, 1080p, frame generation off) and a fresh copy of the bundled **SARC0015** save. Your Play settings and story saves stay separate. A bookmark stores coordinates. Traffic, missions and lighting can differ between runs.

Keep the game in focus. A drive benchmark stays unscored if BUNT loses focus or cannot verify it.

For a useful comparison, keep the same route, driver, worker count and cache conditions. Check [frame times and lows](#performance-and-stutters) alongside average FPS. The [scene guide](docs/scene-diagnostics.md) explains what BUNT records.

If the benchmark cannot prepare SARC0015, extract the complete ZIP including `bench\save` to a writable folder and check your game folder. The benchmark stops before starting the game. Each run uses a fresh folder under `bench-data`. You can remove those copies with BUNT closed.

## Neural rendering

Open **Neural Rendering → Quick setup** and choose **AMD-NR** and a preset. **Off** is the default. Frame generation has its own setting.

AMD-NR runs through OptiScaler with FSR or XeSS. For **lmxxf** or **Daniel NeuralHub**, use the AMD-NR Launcher. Existing AMD-NR profiles still work. To update an older installation, use **Reinstall AMD-NR Suite** and **Reinstall Mochi Runtime** on this page.

Press **Play** to finish setup. Play looks for a compatible model on this PC. If needed, choose your own `nvngx_dlssnr.dll` (310.9.16 or 310.8.0) so BUNT can prepare the model locally with the Mochi package (121 MB). BUNT supplies no model. Skipping setup keeps ordinary upscaling. A manual OptiScaler configuration takes priority.

[Approved updates](#updates) download in the background. Neural rendering costs GPU time and can reduce FPS. Select **Off** to disable it on the next launch. If an older profile already says **Off** and still uses the advanced **Neural runtime**, set that to **Off** too.

**Native Mochi** is not in BUNT. GitHub has blocked the download of its runtime since 22 December 2026. A setting that still says it counts as Off.

## Shaders

**Compile Shaders and Play share one cache.**

- **Shaders → Compile Shaders** prepares known shaders and pipelines before you play. You can skip this step. You can keep changing settings while it runs. They apply to the next launch.
- **Play** shows progress while loading cached pipelines. The menu accepts input once the startup queue settles, after 60 seconds without progress, or after two minutes of preparation. If work remains, it continues in the background. New scenes can still require compilation.
- **System → Shader compiles in play** defaults to **Smooth**. Some objects can appear late while a pipeline builds. One-time effects can still pause the game. **Complete** waits for each missing pipeline, which can cause a hitch.

Both use **System → [Shader build threads](docs/shader-workers.md)**. Leave it on **Auto**, or try **Few** if builds crash.

**You can keep the cache when updating.** BUNT rebuilds affected shaders as needed. The top of the **Shaders** page shows its size with the parts for shaders, pipelines and decoded game data (DirectStorage).

To free up space on the current drive, close the game and use **Shaders → Shader Cache Folder** to move the whole cache to another drive without recompiling. A cache folder that was never played with, such as one of a new installation, gets the lists of the pipelines you drew before from the folder last played with, so they are ready before play again. No compiled code is copied. `BUNT_TAKE_LISTS=0` in the advanced switches leaves it empty, and `bunt-engine.exe take-pipeline-lists <from> <to>` adds them to a folder that is in use. **Fix Shaders** keeps a backup of the entire cache, so rebuilding can use more space.

### Manage or repair the cache

Close the game and the shader compiler first.

| Under Shaders | When to use it |
| --- | --- |
| **Shader Archive** | Export translated shaders to a `.buntshaders` file. Import your own backup for the same game, engine binary, GPU and driver. BUNT fills in missing entries and leaves existing files and driver pipelines alone. |
| **Repair Pipelines** | Check driver cache files and set aside damaged entries for rebuilding. Translated shaders and pipeline lists stay in place. |
| **Cache Storage** | Check the size of each group and move one group to the Recycle Bin. Pipeline lists stay in place. Unknown files or links can disable cleanup. |

Under **System → Shaders → Shader optimizer**, **Auto** applies two experimental passes to the screen probe shader on the current engine. Choose **Original** to skip both on the next launch. See [shader optimizer choices](docs/probe-optimizer.md) for details.

<details>
<summary><strong>Check driver files from the command line</strong></summary>

Close the game and compiler. **Shaders → Repair Pipelines** checks the lengths and checksums of cached driver blobs. Damaged entries move to adjacent `.damaged` files for rebuilding on demand. Existing backups and unreadable entries are skipped. To preview, run `.\bin\bunt-engine.exe repair-pipelines` from the launcher folder with the same `BUNT_CACHE_DIR` as Play. Add `--apply` to perform the repair. A driver can still reject an intact blob on load.

</details>

## Mods and multiplayer

- **[VISE](https://github.com/letilav0/VISE)** is off by default. Turn it on in **Mods → Mod menu**; it then downloads on demand, for single-player. New profiles and the exact old launcher default move to <kbd>Insert</kbd>. BUNT keeps customized profiles. Check **Mods → Mod menu** for your key.
- If another mod uses `bin\xinput1_4.dll` or `bin\vise_core.dll`, BUNT keeps the unrecognized file and skips VISE. Turn **Mod menu** off to keep using the other loader. To switch to VISE, close the game, move the conflicting file outside `bin` and press **Play** again. Only one loader can use a given filename.
- **[Story Quicksave](tools/quicksave/README.md)** requires a package with the mod, game version 1.0.2.1, **Mods** on and **Multiplayer** off. Free up both <kbd>F5</kbd> and <kbd>F6</kbd> in VISE to use it. Set `BUNT_QUICKSAVE=0` in Advanced to disable it.
- **F5 uses the game's autosave slot.** A later autosave can replace it. F6 loads the active slot and can discard progress. Wait for the save confirmation and allow 10 seconds between actions. An early press shows the time left in gameplay.
- Presses during loading, pauses, cutscenes and transitions are discarded. After returning to gameplay or switching back to the game, release both keys for one second and press again.
- **Mods → Open VISE Scripts Folder** opens `bin\scripts\` for Luau scripts. **Get Custom Radio** adds a station for your own music and requires VISE.
- **Mods → Mods (mods folder)** loads `.dll` and `.asi` files from `mods\` at startup. Only install mods you trust.
- **Mods → Mod Order** lists DLLs and ASIs loaded directly by BUNT. Check the ones to enable, move them with the arrows and enter prerequisite filenames separated by commas. The launcher writes `mods/order.ini`. For example, `map.asi=on,base.dll` requires `base.dll` to load first. Missing, disabled, failed and circular dependencies block their dependents. ViceHook still manages its own plugins.
- **Prone Firing** (<kbd>F3</kbd>) is off by default. Turn it on under **Mods** to use it. Existing settings are preserved. It works without VISE. **Install** uses the bundled archive offline. If it’s missing, restore `preinstalled\AddProne.zip` from the complete [BUNT release](https://github.com/sak0a/BUNT/releases).
- **Other community mods** start off. Choose **Install** or turn one on to download it from the author’s GitHub release. BUNT checks the file against the release checksum. Use **Update** for individual mods. **Update community mods by themselves** is off by default. When enabled, Play checks eligible mods at most once every six hours. Multiplayer and benchmarks leave all catalog mods out.
- If Windows reports a security block while fetching a community mod, BUNT pauses automatic downloads for that mod. Check the affected file in your antivirus history and leave protection on. Once the alert has been resolved, a successful manual **Install** or **Update** clears the pause.
  - Need **Mod menu** (VISE) on: [VI Emotes](https://github.com/skicarver522/VI-Emotes), [The Contractor](https://github.com/ZazaTsar/the-contractor), [Leonida Exchange](https://github.com/Geovannisz/leonida-exchange), [ViceNet](https://github.com/trevaun23/ViceNET), [Vice Hustling](https://github.com/Sylvester404/VICEHUSTLING), [ViceGarage](https://github.com/vicegarage/vicegarage). **If the game saves without ViceGarage, cars and boats kept in its lots are gone for good.** BUNT asks before it starts without it.
  - [Protagonist Swap](https://github.com/Sweet-Victory/protagonist-swap-mod) and older [PandaMart](https://github.com/Leering/PandaMart) releases load from the mods folder. **PandaMart v8** uses **Mod menu** with VISE 0.9.8 or newer. Back up saves before upgrading. Move any manually installed phonemod DLL or ASI out of the mods folders first. The launcher copies existing INI settings to the plugin folder only when missing. Leave the saves in place.
  - **Vice Hustling** needs VISE 0.5.0 or newer and its Luau plugin. If a RydeMe trip crashes, keep a backup and compare a stock destination and driving to the same building. Include the mod version and destination in your report. See also [upstream issue 652](https://github.com/JaxeMaster/Jaxe/issues/652).
- [VISF](https://github.com/fxceless/VISF) lists VODKA and LARP as supported hosts. Compatibility with BUNT is unverified. VISF and VISE both install `xinput1_4.dll`. Keep them in separate installations to avoid replacing either loader.
- **Kerosene** and **FasterMP** require **Mods (mods folder)**. Multiplayer requires the matching VISE 0.4.0 bundle and patched core to run the mod menu. Kerosene retains its separate compatibility check.
- **Mods → Kerosene menu** is off by default. Choose a channel under **Kerosene updates**.
  - **BUNT managed** (default) pins [Kerosene v0.15.0-alpha](https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.0-alpha). The full package uses F12 by default and supports controller navigation once open. Launcher-only installs without a matching patch use the original menu and its shortcuts.
  - **Latest upstream** lets Play automatically download and run third-party releases. Shortcuts and compatibility can change. When the menu is enabled and eligible, Play checks at most once every six hours after installation. It verifies the matching archive against the SHA-256 published by GitHub. If a check fails, Play can reuse a complete cached copy from the selected channel.
  - With the game closed, **Mods → Add-ons → Update Kerosene** shows the installed, managed and latest available versions. Confirm to download again, even if the version is unchanged. **Restore managed Kerosene** beside it returns to the BUNT pin, stops upstream updates and keeps your settings. Restoring offline requires a cached copy of the managed version.

To join a server, enable both **Mods → Mods (mods folder)** and **Mods → Multiplayer**, enter free roam and press <kbd>F7</kbd>. Press <kbd>R</kbd> to refresh and <kbd>Enter</kbd> to join.

## Performance and stutters

**During play**, press **F1** for the full panel. Enable **F10 → HUD → VRAM and streaming history** to see a minute of memory use and pending storage work. Press **Ctrl+F1** at the moment you notice a hitch, even with the panel hidden. After playing, open **Support & Updates → Save Logs** and find the mark in the timeline.

After a normal run, **Play → Last session** shows the time played and the frame rate, also in busy areas. With **Hitches** in the layout it also counts the frame intervals of 100 ms or more over the whole session, including menus and loading.

### Read the performance overlay

To change the panel key, enter `BUNT_PERF_KEY=F9` (or another key name) under **System → Diagnostics → Advanced switches** and restart the game. Hold Ctrl with the selected key to mark a problem. The labels show the default key.

Starting with the overlay hidden, press **F1** once for the full panel, twice for the compact panel, three times for a single line and four times for just FPS on a transparent background. A fifth press hides the overlay.

The strip shows readings such as `60 FPS  16.7 ms  CPU  32%  GPU  97%`. **CPU** is the game's share of all logical processors. Choose **F10 → HUD → F1 panel → strip** to go straight to it. Toggle **Frame rate**, **CPU** and **GPU load** independently. With frame generation active, **GAME** is the rendered rate and **OUT** includes generated frames. Milliseconds always refer to game frames.

![F1 strip with CPU hidden, 60 game FPS, 16.7 ms, 120 output FPS and 97% GPU load](docs/f9-strip.png)

| What to check | How to read it |
| --- | --- |
| **FPS and frame time** | `45 (90) FPS` means the game renders 45 frames per second and displays 90 with frame generation. Compare the first number when tuning the game. |
| **Profile and GPU profile** | The full panel shows the console and the launcher’s GPU profile on separate rows. Auto labels RX 400/500 cards **Legacy**. **Other** also covers launches without a profile. GPU fixes still depend on the actual device. |
| **Upscaler** | Look for the provider on the full panel. `DITTOSR 0.7.1 LOADED` means BUNT found its DLL in the process. `FSR 4 EXACT` identifies the native Exact pack with a 4.x context. Lite **REQUESTED** and AMD-NR **SET** identify configured models. Use Home to check changes made inside OptiScaler. |
| **Frame gen** | Read the generator and multiplier separately from the upscaler. XeSS lists its reported multiplier and adds **OPTISCALER** or **AMD-NR** for a loaded managed proxy. **WAITING** means no generated frame count yet. A manual OptiScaler setup can report **UNKNOWN**. |
| **Graph and lows** | Spikes in frame time and falling 1% or 0.1% lows can reveal pauses even when average FPS is high. |
| **CPU and GPU** | Check the busiest CPU threads, clock speeds and GPU load. CPU clock is an estimate. GPU busy time per game frame comes from queue activity and excludes generated frames. |
| **Likely CPU or GPU limit** | This estimate uses GPU queue activity and the busiest BUNT thread. The panel omits it near the base frame cap, with VSync on, or when readings are missing or inconclusive. A busy worker alone cannot prove what limits FPS. |
| **RAM** | Full F1 shows physical RAM in use, total capacity and available space. The bar splits usage into **BUNT** (private RAM) and **OS + other** (Windows, drivers, shared pages and other apps). The unfilled part is available. Compact F1 keeps BUNT and available RAM on one line. |
| **Commit** | The full RAM display also shows system commit, its current limit and how much is left. Windows can run low on commit even with physical RAM available. If Windows cannot report BUNT’s private working set, F1 omits the split. Toggle these readings under **F10 → HUD → RAM**. |
| **VRAM** | Compare usage with the budget. The full panel breaks down VRAM by pool. |

**Missing CPU temperature?** Check **F10 → HUD → CPU temperature**. Both F1 views show °C on the **CPU** row when one of these sources provides a reading, in order of preference.

1. **HWiNFO** with shared memory enabled.
2. **MSI Afterburner** with CPU temperature monitoring enabled.
3. **[AMD Software: Adrenalin Edition](https://www.amd.com/en/resources/support-articles/faqs/DH3-038.html)** with CPU Temperature tracked under **Performance → Metrics**. Select **Start Logging** (default **Ctrl+Shift+L**). Keep the default log folder (`%LOCALAPPDATA%\AMD\CN`). BUNT checks for new rows in the latest `Hardware.*.CSV` file. Allow a few samples for the reading to appear. Use the same hotkey to stop logging.

BUNT never starts or installs a monitor. If none reports a valid CPU temperature, BUNT leaves it out. A zero in Adrenalin counts as unavailable. A stopped log's last reading expires within 15 seconds of the last observed update.

<details>
<summary>Streaming, shader preparation and advanced performance settings</summary>

### Texture streaming and shader preparation

BUNT can read textures from different addresses in parallel and prioritize small uploads within a frame while keeping older requests ahead. It can reuse up to 64 MiB of prepared BC7 texture data. Compatible CPUs can decode BC6 and BC7 data with AVX-512, and the GPU can help unpack eligible BC1 textures.

When a shader pipeline makes a frame wait, BUNT can give it priority on the next launch. It also prepares pipelines in idle moments. Capped Radeon play can adapt to alternating short and long frames. These paths depend on the workload and hardware. See [Radeon streaming and pacing](docs/radeon-streaming.md) and [automatic GPU and CPU settings](docs/scene-diagnostics.md#automatic-paths) for conditions and overrides.

<details>
<summary><strong>Read frame traces and hitch reports</strong></summary>

Press **Ctrl + F1** when you see or hear a problem. After playing, choose **Support & Updates → Save Logs** and open `timeline-<date>-<time>.txt` in the ZIP. Tell the developer what happened at each mark, for example “mark #2, the road disappeared.” Normal info logging is enough.

For recurring problems, choose **F10 → HUD → Ctrl+F1 category** and confirm General, Visual, Audio, Stutter, Input or Streaming. The choice lasts until you change it or restart. You can still press **Ctrl + F1** with the HUD hidden. Automatic checks run even if you never press it.

The timeline lists boot milestones, marks, frame spikes, stalls and recognized failures in log order, plus the latest available hitch totals. Compare frame numbers because the spike report can arrive after your mark. A mark records the category, frame number when you pressed the keys, pending pipelines, draws and dispatches dropped since the frame meter last reset, and running totals for shader cache misses, logged errors and warnings.

The launcher checks the two newest run logs in the ZIP. For each run with matching events it keeps the latest 24 of each type and the largest logged spike if it fell outside that list. Smaller ZIPs and uploads cover only their included excerpts. If the mark is missing, check the full desktop ZIP.

For more context, use **Support & Updates → Open Logs** and search the matching `run-*.log.err` for `perf log: mark` or `frame spike`. With info logging on, BUNT starts checking after 12 intervals. It logs the worst interval of at least 50 ms and over twice the recent median, at most once every five seconds.

Compare the longest on-demand pipeline wait with GPU waits. The waits can overlap, so adding them can overstate the delay. Thread load, clocks, temperatures, memory and system-wide disk reads are nearby samples. Disk activity alone cannot identify the cause.

After the first successful base-frame Present and a frame with at least 500 draws, BUNT checks for frame starts continuing without a successful Present. It logs one warning per stall after 20 seconds by default. Change the threshold with `BUNT_STALL_S` in seconds. Zero disables the stall watcher. An unchanged picture that keeps presenting successfully can escape this check.

For startup problems, search the run log for `boot stage=`. Times are milliseconds since engine startup. `first_scene` marks the first frame with at least 500 draws. The game may still be loading at that point. **Support & Updates → Open Logs** opens the folder containing `launcher/play-history.csv`. The launcher keeps the latest 20 Play attempts locally, with selected settings, exit code, last observed boot stage, latest FPS sample and hitch counts when available. It excludes this file from Save Logs. Closing the launcher early can leave an entry marked `started`.

With info logging, BUNT keeps the last eight frame intervals in memory. A **Ctrl + F1** mark, a gap of at least 100 ms, a relative frame spike or a nonzero base Present result saves that context, the triggering interval and the next three to the run log. Search for `frame trace`. Automatic captures are limited to one every five seconds. Manual marks bypass this limit. Nearby captures share rows. Every hitch still counts.

Search the run log for `hitch attribution` or look for `signal=` in the Save Logs timeline. Relative spikes can trigger below 100 ms when a new worst interval is at least 50 ms and exceeds twice the recent median. The strongest measured signal must cover at least half the interval and win outright. Ties and weak signals appear as `unexplained`. CPU preparation, GPU fence waits, pipeline waits, texture residency and Present can overlap. Background storage activity alone cannot establish what blocked the frame.

To disable per-frame collection, set `BUNT_FRAME_TRACE=0` in **System → Diagnostics → Advanced switches** and restart. For a short recording of every frame, set `BUNT_FRAME_TRACE=1`. A number from 10 to 99 records each frame of at least that many milliseconds with those beside it. Continuous logging can produce large files and affect performance. Remove the switch and restart to restore automatic capture. A bounded queue skips records under load and reports the count in `skipped`. The final queued records can be lost at exit.

- Match `frame` and `mark` to the timeline. Compare `interval_us` with CPU preparation (`prepare_us`), GPU fence waits (`gpu_wait_us`) and time in base Present calls (`present_us`). `non_ok` counts base calls that did not return success code zero.
- `gpu_busy_est_us` estimates activity from the existing card clock when available. A missing value means no estimate. It is not a GPU timestamp measurement.
- `pipeline_max_us`, `compiled`, `pending` and `shader_misses` show compilation pressure. `storage_us` and `storage_bytes` describe completed storage work. `residency_us` records texture residency waits. Worker time can overlap and span several frames. Compare these signals together without adding them.

</details>

<details>
<summary><strong>Check scheduling, texture and pipeline activity</strong></summary>

BUNT tracks live texture allocations by shape and format, and reports skipped draws and dispatches by reason. Look for `texture allocations`, `dropped work totals` and `optimization work` in the engine log. These counters include startup. `shortcuts since the start` counts where BUNT did otherwise than the console because it could not wait or had nothing to give: presents ahead of an unmet wait, rays before their scene was built, parts of mesh dispatches. To check a benchmark folder for actual work, run `python -B .agents/skills/bunt-performance/scripts/compare.py --activity <folder>`. Add `--require strip_bytes` to fail when multi-row detiling did no work. A zero can be normal, for example when all shaders were cached.

Adaptive background texture decoding, idle pipeline preparation and validated warm ordering are enabled automatically. Set `BUNT_ADAPTIVE_DECODE=0`, `BUNT_IDLE_PREWARM=0` or `BUNT_WARM_MANIFEST=0` to isolate a problem. The warm list contains ordering hints. BUNT still checks the driver cache separately.

**Scheduling experiments**

All of these run automatically. To disable one, add its switch below in **System → Diagnostics → Advanced switches** and restart. Remove the switch or set it to `1` to turn it back on. Gameplay performance is unverified.

| Disable with | Default behavior |
|---|---|
| `BUNT_PREWARM_WAITS=0` | Keep up to 128 peak graphics pipeline waits of at least 1 ms in `pipelines/graphics-waits-v1.txt`. On the next start, prioritize matching listed pipelines. The order of unranked entries stays stable. Remove the file while the game is closed to reset history. |
| `BUNT_PIPELINE_INHERIT=0` | Apply the configured `BUNT_WAIT_BOOST` priority while a draw or dispatch waits, including waits that start during compilation. |
| `BUNT_KNOWN_VARIANTS=0` | Prepare 626 pipelines in the background that the title is known to create only when play first needs them. The list names shader hashes and graphics state. The shaders come from this PC, and one it has not got is skipped. They are made at the menu and while loading, where nothing waits for them, and the rest at the next start. `play` has two workers go on in play. The `pipelines first needed in play` line reports what play still waited for, with the list on or off. |
| `BUNT_DSTORAGE_BYPASS=0` | When staging space is full, allow the head of another queue in the same priority class to proceed if it uses no staging. Compare `staging_blocks`, `staging_bypasses` and late status counts in `storage waits`. |

</details>

</details>

### Launch recovery

Keep the launcher open during Play. Three distinct log samples with at least 1,500 draws per frame qualify a local graphics snapshot, even if the game crashes later, but not if the graphics card stopped responding. This is a rendering heuristic. A failed launch with boot records and no qualifying sample can offer those choices once on the next Play. The launcher checks the engine, title, save profile, GPU and Advanced switches. Tune, benchmarks and multiplayer are excluded. The whole log is searched for these samples. Recovery uses `settings-recovery.ini` for F10 and the same saves. The next normal Play uses your own settings.

**After the graphics card stopped responding,** the next Play with the same settings asks once, within 24 hours, whether to start with 30 FPS, no generated frames and none of the trials you turned on in Advanced switches. What you turned off there stays off. A no is remembered as well. It says nothing if you play that way already, or if Advanced sets a frame rate or a generator. It cannot bring back progress you had not saved. `BUNT_GPU_RECOVERY=0` in Advanced switches turns the question off.

## Saves and backups

Use **Saves → Profiles** with the game closed. **New** starts empty. **Copy active** copies the current title's saves into a separate profile. **Rename** changes a custom profile's display name. **Select** changes the active profile. Each profile has its own game data and backups. The default profile keeps the original folders.

Save first, then use **F10 → Controls → Save profile** to switch by restarting the game. The choice persists across launches. A named profile uses `%LOCALAPPDATA%\BUNT\save-identities` and requires the launcher to manage `BUNT_DATA_DIR`. If a selected folder goes missing, run `.\BUNT.exe -SaveIdentity default` with the game closed to return to the original saves.

### Move to another PC

Select the same game on both PCs. Keep a copy of the originals until you’ve checked the new installation.

| What to move | How to move it |
| --- | --- |
| **Settings and controls** | Close the game and compiler. In **System → Portable Profile**, choose **Export**, then **Import** the `.buntprofile` on the other PC. It carries supported launcher choices, saved setups, F10 settings, picture presets, HUD layout, bindings from the default files and mod order. BUNT backs up files it replaces. |
| **Story progress** | Save first. Use **F10 → Controls → Portable save → Export ZIP** and pick a new filename. On the other PC, select the intended save profile before using **Restore ZIP**. BUNT closes the game for the file picker and restarts it even if you cancel. Restore asks for confirmation, validates the save and backs up the active profile before replacing it. |
| **Mods and custom files** | Install your [mods](#mods-and-multiplayer) separately. Copy any custom binding files selected with overrides. Game paths, Advanced switches and local history stay on the original PC. |

### Import and restore saves

**Importing a readable PS5 story save?** Close the game and run `.\bin\bunt-engine.exe import-ps5-save --list-slots` from the launcher folder in PowerShell. Then run the import again with the ASAV file path in place of `--list-slots`. Use `--profile` for the destination and `--slot` for a free manual slot. BUNT protects occupied slots.

All installations of BUNT under one Windows account share saves and in-game settings in `%LOCALAPPDATA%\BUNT`. The first start copies them there from `%LOCALAPPDATA%\jaxe`, the folder of Jaxe, which earlier versions of BUNT used too. The saves in Jaxe’s folder are only read. If the copy does not work, BUNT says why, uses the saves where they are and tries again at the next start. The copy needs room on the drive with `%LOCALAPPDATA%`, also when you had moved Jaxe’s folder to another one.

From then on, BUNT and Jaxe have saves of their own. If you play in Jaxe or in an older version of BUNT later, the Play page says that Jaxe’s folder has saves that BUNT does not have, until you take them over or say no. Without the window, `-NoGui` says it in the console. **Saves → Import Saves from Other Launchers** lists all of Jaxe’s save profiles at any time. BUNT asks first, names both profiles and backs up its own saves.

If one of the two folders is a link to a drive that is not connected, BUNT says so and starts no game. Connect the drive and try again. Do not remove the link: BUNT would take the old saves from the other folder, or begin without any.

<a id="the-cache-moves"></a>
**The cache** with the prepared shaders and decoded game data can have many gigabytes and is not copied. It moves from `%LOCALAPPDATA%\jaxe\cache` to `%LOCALAPPDATA%\BUNT\cache`. That takes seconds and no room, and you keep everything that is prepared. Jaxe and versions of BUNT from before this then prepare their own again, which makes their next start long once. So BUNT asks first when it looks as if you use Jaxe as well: there is a save or a setting in Jaxe’s folder that is newer than BUNT’s last log, this BUNT has no log yet, or Jaxe is installed beside BUNT. If you leave the cache with Jaxe, BUNT prepares its own instead.

- If BUNT asks, then until you answer it uses and fills the cache where it is, and **Fix Shaders**, **Shader Cache Folder** and **Cache Storage** act on it there. After that BUNT changes nothing in Jaxe’s folder any more, unless you chose a cache folder in it yourself.
- If Jaxe’s folder is on another drive, the cache stays on that drive and moves beside Jaxe’s folder, to `BUNT-cache`. `%LOCALAPPDATA%\BUNT\own-cache.txt` keeps the place. While that drive is not connected, BUNT says so and starts no game. If another drive has its letter or the folder is gone, BUNT asks before it begins a new cache.
- It only moves while the game, the shader compiler, Jaxe and other BUNT windows are closed. Otherwise BUNT says why and goes on with the old place.
- With a cache folder of your own choice nothing changes, and there is no question.

> [!WARNING]
> Close the game in both installations before switching saves. **Import Saves from Other Launchers replaces all current slots.** BUNT copies the source saves. Later changes stay separate.

- **Saves → Import Saves from Other Launchers** searches AppData, the game folder and nearby installations. Check the source, date and slots or use **Browse**.
- For a ZIP or unpacked save, choose **Import Save** or **Import Save Folder** respectively.
- If a newer copy of a slot has an incomplete manifest or missing files, BUNT can use the newest complete version of that slot. The import dialog identifies the recovered slot and version. Keep the original folder and check your progress in **Load Game** before saving again. Older builds sharing the same saves may discard earlier versions.
- **Restore Save Backup** lists snapshots made before imports and restores, plus the three most recent launch backups.

Windows save updates retry access and sharing errors up to four times per operation, with 25, 50, 100 and 200 ms delays. Disk-full errors still return immediately.

### Files and folders

| Location | Contents |
| --- | --- |
| `%LOCALAPPDATA%\BUNT\data\<title ID>\` | Shared saves, storage and in-game settings |
| `%LOCALAPPDATA%\BUNT\backups\` | Save snapshots, independent of the shader cache |
| `%LOCALAPPDATA%\BUNT\cache\` | Default shared cache for shaders, pipelines, decoded game data and other files. `%LOCALAPPDATA%\jaxe\cache\` instead if you have not answered yet whether that one moves, or `BUNT-cache` beside Jaxe’s folder if that is on another drive |
| `bunt.ini` and `profiles.json` | Launcher preferences and saved setups in each installation |
| `logs\` | Session logs and benchmark results in each installation |

If you edit `Extra=` in `bunt.ini` while the launcher is open, the next save or **Play** picks up the change and updates **Advanced switches**. If you also changed that field in the launcher since the last save, the launcher value wins. Use an empty `Extra=` line to clear the switches. Close the launcher before editing other settings in the file.

## Updates

| Component | How it updates |
| --- | --- |
| **BUNT** | BUNT only takes releases of BUNT, never of Jaxe, and skips pre-releases. Use **Support & Updates → Check Updates** or enable **Check for updates** beside **Play** (off by default). You can install, skip or cancel. If the check fails, BUNT asks before continuing offline. |
| **Rendering packages** | Play checks XeSS, ANR FG, AMD-NR Suite, Mochi and AMD-NR Launcher as needed. Your BUNT build sets the approved versions. Windows BITS downloads updates while you play. A later launch verifies hashes and applies the updates before the game starts. |
| **Mods** | VISE checks for updates at most once every six hours during normal launches. **Mods → Add-ons** has separate update actions for VISE, Kerosene and FasterMP. |

**Switch versions or roll back** by closing the game and selecting the sidebar version number or **Support & Updates → Switch Version**. Confirm a [release](https://github.com/sak0a/BUNT/releases). BUNT checks the ZIP size and SHA-256, installs in place and restarts, preserving settings, saves and bindings. A version from before BUNT had its own folder uses the saves in `%LOCALAPPDATA%\jaxe` again, without what you played since. If the cache has moved to BUNT’s folder, that version prepares one of its own.

### Everything is called BUNT

Files, folders and settings that had Jaxe’s name have ours now. An update takes everything you have along by itself: settings, saved setups, controls, mods, saves and the cache. Files with the old names, such as a `.jaxeprofile` from a friend, a `.jaxeshaders` archive, or `JAXE_…` in **Advanced switches** and in scripts, go on working.

| Before | Now |
| --- | --- |
| `bin\jaxe.exe`, the game’s program | `bin\bunt-engine.exe` |
| `jaxe.ini`, the settings of the launcher | `bunt.ini`. The old one is kept as `backups\settings-before-bunt.ini` |
| `%LOCALAPPDATA%\jaxe`, the folder of Jaxe | `%LOCALAPPDATA%\BUNT`, [see above](#import-and-restore-saves) |
| `JAXE_…` switches | `BUNT_…`. If both are set, `BUNT_…` counts |

**Some programs know the game by the name of its file.** To them `bunt-engine.exe` is a new one, so give them what you had for `jaxe.exe` once more:

- **AMD Software** and the **NVIDIA app**: a profile of your own for the game, for example with Anti-Lag, Radeon Chill or a limit of the frame rate. The one of **Fixes → NVIDIA shader heap** has to be set again there.
- **Windows → Graphics settings**, if you picked the graphics card there.
- **Overlays, recording and measuring**: RivaTuner, CapFrameX, OBS, Process Lasso and the like.
- **A firewall rule** or an exception in an antivirus that you made yourself.

**The next start on a Radeon is a long one, once.** AMD’s driver keeps prepared shaders by the name of the program and does not find those of `jaxe.exe`. BUNT’s own cache stays as it is. What the driver kept for `jaxe.exe` stays on the drive. **Reset Shader Cache** in AMD Software removes it, but also what it has for all your other games and for `bunt-engine.exe`. So if you want that, do it before the long start.

**Mods** from **Mods → Add-ons** work as before. Some mods with an installer of their own, such as those of VISE and ViceNet, look for `jaxe.exe` and may not find the game. Use **Mods → Add-ons**, or put their files into the `mods` folder by hand. Tell the author that the program is now called `bunt-engine.exe`.

### The Classic launcher is gone

BUNT used to come with a second launcher window as well, `BUNT Classic.cmd`. `BUNT.exe` has everything it had, and the same settings, setups, saves and mods. The first start after the update deletes `jaxe.ps1`, `jaxe Launcher.cmd`, `BUNT Classic.cmd` and `Jaxe-Irradiance-Limit.cmd` from the BUNT folder. Shortcuts to them on your desktop, in the Start menu and in the task bar open `BUNT.exe` from then on. Three things you may have to change yourself:

- **BUNT in Steam** as a non-Steam game that opens `jaxe Launcher.cmd`: in Steam right-click the entry, choose **Properties**, and set **Target** to `"C:\your BUNT folder\BUNT.exe"` and **Start in** to the folder. If the target is `powershell.exe` or `cmd.exe`, also empty **Launch options**. To start the game without the launcher’s window, put `-NoGui` there.
- **A script, a hotkey program or a scheduled task** that starts `jaxe.ps1` or one of the `.cmd` files: start `BUNT.exe` with the same parameters. Leave out `-Classic`.
- **A shortcut for all users** of the PC, which BUNT may not change: make a new one with **System → Create Desktop Shortcut**.

If you miss something, [tell us](https://github.com/sak0a/BUNT/issues). **Switch Version** goes back to a version that still has it.

**The window stays empty?** After 12 seconds BUNT asks whether to open a plain window, which is drawn without the graphics card, or to start the game right away. You can open the plain one yourself: press Windows + R and enter `"C:\your BUNT folder\BUNT.exe" -PlainWindow`.

### Going back to Jaxe

Install BUNT into a folder of its own, never over Jaxe. To go back, close BUNT and start Jaxe from its folder. Jaxe goes on with the saves in its own folder, as they were when BUNT copied them. To take newer progress along, use **F10 → Controls → Portable save → Export ZIP** in BUNT and import the ZIP in Jaxe. Launcher settings stay in each folder. **System → Export Settings** and **Import Settings** carry them over. The other version may prepare shaders again.

## Troubleshooting

**A file of BUNT is missing**, for example `bin\bunt-engine.exe`? An antivirus may have moved it to quarantine. Leave the protection on and look at its history. Then put the file back:

- **You used Setup.** Run `BUNT-Setup-v*.exe` of the same version again and choose **Yes**. It puts missing files back and leaves everything else as it is, with your settings, saves, profiles and caches. The version is at the bottom left of the launcher. Setup of another version does not repair.
- **You used the ZIP.** Copy the missing file from `BUNT-v*.zip` of the same version. If you extract all of it over the folder, keep a copy of `bin\bindings.ini` first.

If it is taken again, [report the detection](https://github.com/sak0a/BUNT/issues). A damaged file is not missing for Setup, except for `BUNT.exe` and the engine, which it replaces. Delete any other damaged one first, then run Setup.

**You uninstalled BUNT and want it back?** Your settings stay in the old folder, and Setup only starts in an empty one. Run Setup into a new folder first. Then copy `bunt.ini`, `profiles.json` and `bin\bindings.ini` from the old folder into it.

**Check the installation** if the game or Compile Shaders exits immediately. Keep
`BUNT.exe` beside the `bin` directory. Extract the full ZIP to
a new folder so `bin/bunt-engine.exe`, `bin/D3D12` and `bin/shader-replace` come from the same
release. A source build produces `target/release/bunt-engine.exe`. A script looking for
`victory.exe` targets a different executable. If you have set `BUNT_SHADER_REPLACE`,
check that it points to the matching replacement shader directory.

**Report shader compilation errors** using **Support & Updates → Save Logs** after a failed
compile. The manual ZIP includes the latest completed attempt's output and exit
code. Review it before sharing. Automatic game reports exclude these compiler logs.

| Symptom | First thing to try |
| --- | --- |
| **Game folder rejected** | Select the directory containing `MicrosoftGame.Config` and the executable it names. Check whether there is another folder inside the one you picked. |
| **Missing DirectX runtime** | Use **System → Update DirectX** to check and repair the DirectX 12 Agility SDK in `bin\D3D12\`. |
| **Lost signal in fullscreen** | Set **System → Window → Borderless (No Signal fix)**. |
| **Graphics broke after an update** | Close the game. Try **Shaders → Repair Pipelines** first. **Shaders → Fix Shaders** moves the whole cache aside so BUNT can rebuild it. Expect a longer first launch after a full reset. |
| **The game closes at New Game in the console game**, in the mission "Feng Shui" | It was seen so far only where the game lies on a hard disk. Copy the game to an SSD, or move only its folder `pack\shared_minigame000` there and put a link (`mklink /J`) in its place. Two players of other ports got past it that way. |
| **The game closes at the delivery in "Fully Catered"** | This version of the game stops there in other ports too, and nothing in BUNT changes that. One player got past it: copy your saves, load one from before the mission in front of it, play that mission again, save, close the game, start it and wait for the message. |
| **Crashes with add-ons** | Disable the mod menus, multiplayer and **Mods (mods folder)**. Re-enable one at a time to isolate the problem. |
| **Low FPS or intermittent pauses** | Turn frame generation off and repeat the same route. Compare [F1 readings](#performance-and-stutters) and check **Last session** after exiting. |

The **Fixes** page offers targeted changes. The Radeon lighting fix is opt-in and uses extra VRAM. Apply one at a time and use **Reset** to undo it.

<details>
<summary>Radeon troubleshooting for flicker, hangs and missing sights</summary>

### Testing Radeon lighting and shadow flicker

On RDNA 2, 3, 3.5 and 4, **Fixes → Flicker protection** defaults to **Auto**. You can try the suggested test immediately. **Play** also shows a hint after repeated severe brightness dips during gameplay. The monitor can miss visible flicker or count changes you cannot see.

The launcher picks the first matching test.

| Current settings | One-game change |
| --- | --- |
| Low global illumination on Series S, Series X or PS5 Pro | Raise global illumination to Medium. Shadow settings stay the same. FPS may drop. |
| Manual RT sun shadows on Series X or PS5 Pro | Return RT sun shadows to By level or Auto. |
| PS5 Pro with RT sun shadows on Auto | Set RT sun shadows to Low. On RDNA 2, 3 and 3.5, also set regular sun shadows to Medium if on Auto. |
| Series X with RT sun and moving shadows on Auto | Turn off RT moving shadows. Moving objects may lose shadows. |

Ultra reflections already force High global illumination. Series S only offers the global illumination test.

Choose **Try next game** and keep the launcher open. After restarting the game, compare the picture and frame rate at the same spot under the same lighting. If it helps, choose **Keep for this setup** after exiting. Auto then reuses that change for the same GPU, engine, shader package and console profile. Otherwise the next normal launch restores your original settings. **Undo** forgets a saved result.

**Off** suspends tests and saved changes. **Aggressive** tries the suggested change on every eligible launch, including Medium global illumination when you selected Low. Resetting manual RT sun shadows still requires an explicit test. Use the current engine with bundled shaders. The separate Radeon lighting workaround stays opt-in and disables these tests when active.

### Testing RX 7900 XT hangs during the dive or while driving

On Windows, select the **Newest** engine. In **System → Diagnostics → Advanced switches**, remove any manual `BUNT_LEAVE_OUT` entry for `9bfc2a16c35cb95b` so the dive mesh draws. The targeted workaround is **on by default for detected RDNA 3 and 3.5 adapters**. Restart after changing a setting and replay the same section.

| Setting | What changes |
|---|---|
| `BUNT_AMD_LOD_FIX=0` | Turn off the workaround for comparison. |
| Unset, `BUNT_AMD_LOD_FIX=auto` or `BUNT_AMD_LOD_FIX=rdna3` | On RDNA 3, four pixel shaders skip the fade between detail levels for trees, water, world materials and ropes or carpet. The rope and carpet shader keeps its cutout test. |
| `BUNT_AMD_LOD_FIX=all` | If the same hang persists, extend the RDNA 3 workaround to nine more fade shaders. |
| `BUNT_AMD_LOD_FIX=wide` | If it still hangs with `all`, also skip the same fade in 69 more shaders. More objects can change detail abruptly. |
| `BUNT_AMD_LOD_FIX=1` | The original Windows AMD experiment skips fading in three shaders, including cables. |

The RDNA 3 modes use the detected adapter (including RDNA 3.5), keep the cable fade and turn off conservative rasterization for one cable draw type. The indirect mesh guard stays at your chosen setting. Custom shaders take precedence.

**Waxman Island test for RX 7000.** BUNT automatically runs the reported mesh as compute on detected Windows RDNA 3 and 3.5 adapters with native mesh support. Leave LOD on Auto. For a comparison, choose one override in **System → Diagnostics → Advanced switches** and restart. Wait for shader preparation after each change.

| Setting | Effect |
|---|---|
| Unset or `BUNT_RDNA3_WAXMAN=auto` | Select the reported mesh program for compute with any pixel partner. Other meshes stay native. Up to 256 MiB of scratch space may be needed. `BUNT_MESH_COMPUTE=0` blocks Auto. |
| `BUNT_RDNA3_WAXMAN=depth` | Keep native mesh and test depth rejection for the dock rope and carpet pair. Only eligible single-sample, reversed-depth pipelines use it. Quad-masked draws retain their original cutout. Watch for filled holes, sky specks and missing surfaces. |
| `BUNT_RDNA3_WAXMAN=compute` | Restrict the same compute renderer to that exact mesh and pixel pair. Check geometry, shadows, frame pacing and memory use. |
| `BUNT_RDNA3_WAXMAN=0` | Disable both trials, including the original reported-mesh switch. |

Depth and pair-only compute require the RDNA 3 LOD fix and skip custom replacements. The explicit Waxman setting takes priority over `reported`. Auto and `reported` are independent of the LOD fix. Remove any exclusion for the reported mesh before testing.

Look for `RDNA3 Waxman trial pipeline created` for the pair trials or `BUNT_MESH_COMPUTE` for compute pipeline creation. `RDNA3 mesh compute draw recorded` confirms recording the first compute draw. Set `BUNT_RDNA3_WAXMAN=0` and restart to restore native rendering. Removing both switches restores Auto. Compare the same camera pan by the first guard and the return behind the containers with the same scale, guard and logging settings. Report attempts, hangs and any visible differences in [#158](https://github.com/JaxeMaster/Jaxe/issues/158). Test wide LOD separately.

Look for `LOD dither disabled` in the log (`6590393ed93ff071` for the dive). Check for abrupt detail changes, overlapping objects and thinner cables while moving. If it hangs again, enable **Crash data** before repeating the same route, then use **Support & Updates → Save Logs**. Note where it happened and which setting you used. Set `BUNT_AMD_LOD_FIX=0` and restart to restore the original fades and cable rendering. Remove the switch to return to automatic selection. No shader cache reset is needed.

The launcher defaults **Indirect mesh dispatch guard** to **Profile**. On RX 7900 XT and XTX the current engine checks three shader pairs reported in [Log Jam and Waxman Island hangs](https://github.com/JaxeMaster/Jaxe/issues/158). Other GPUs keep the guard off under Profile. Saved choices take precedence, so select Profile if you previously saved Off. Restart after changing it. The guard may discard invalid draws or cost FPS. A hang was also reported with full checks enabled. Look for `indirect mesh guard recorded` and `Reported` in the log. For a direct launch set `BUNT_GUARD_MESH_INDIRECT=reported`. An explicit override wins over the launcher choice. Use 0 to disable or 1 for full checks.

### Testing a missing red dot on AMD

The current engine automatically tries the known red-dot sights on Windows when the active GPU is an AMD RX 6000, 7000 or 9000 running Wave64. Leave wave width and AMD crash protection on **Auto**.

If the dot is missing, choose **Newest**, reset both reticle overrides in **Fixes**, remove any custom `BUNT_AMD_LEAVE_OUT` list and restart. The legacy native fix disables automatic sights. In the log, check `RET-B: reticle relay selection` for `mode=Extended`. While aiming, look for `RET-B: bounded alternative reticle draw` with `recorded=true` for both Color and Mask on the same mesh.

To compare the same weapon and sight with the relay off, set `BUNT_ASTRA_RETICLE_RELAY=0` in **System → Diagnostics → Advanced switches** and restart. Use `standard` for the original RX 9000 pair only. Removing the switch or setting it to `auto`, `1` or `extended` restores automatic selection after a restart.

</details>

### Report a bug

1. Open [BUNT’s issues](https://github.com/sak0a/BUNT/issues). Include the version, CPU, RAM, GPU, VRAM, driver and steps to reproduce. Do not report BUNT problems to Jaxe unless Jaxe’s own build has them too.
2. Use **Play → Copy Launch Info** for the profile, resolution, upscaler and switches. Mention active mods and frame generation. For stutters, attach a **Shift + 2** capture of the full F1 panel.
3. **Support & Updates → Save Logs** saves a full ZIP to your desktop. For large logs, attach the smaller `bunt-share-*.zip` if available. Review it for private information first. Enable **System → Crash data** or **Debug mode** only when collecting additional diagnostics.

**Support & Updates → Send Feedback** sends a report to BUNT’s private Fluxer reports channel. A Fluxer account is optional. Members with the BUNT **Tester** role can use **Tester Login** for higher report limits. The launcher asks before sending crash reports by default. Feedback can include recent logs and settings, with user names, PC names and network addresses redacted.

An explicit HTTPS `BUNT_REPORT_URL` can direct ordinary reports to your own service.

<details>
<summary>Read GPU stall reports and diagnose late textures</summary>

#### Reading a GPU stall report

If the game freezes and then exits, find the first `stall: no frame begun` line in the matching run's error log. A `RelayDeviceCheck` entry shows how long the relay has been inside `GetDeviceRemovedReason` when sampled. Zero queued flights can still mean the relay is working on a batch. Compare its landing targets with the fence values recorded just before landing.

`UINT64_MAX` is a device removal signal. If the driver returns an error, the relay logs its code before collecting the longer GPU report. A fence wait ending by itself does not establish that frames resumed. Include the action immediately before the freeze when reporting it.

#### Reading a stutter or late texture report

The full **F1** panel can plot VRAM use against its budget and the fraction of storage batches still pending on their first check. **F10 → HUD** toggles this history. It holds 120 samples taken at half-second intervals while the panel updates.

On Windows, **F10 → HUD → Drive load** controls the active-time bars in full **F1**. **Game disk** and **Cache disk** show the physical drives holding the game and decoded cache. **Shared disk** means both use the same device. The percentage includes reads and writes by all programs. A dash means the reading is unavailable.

Press **Ctrl+F1** when something loads late, then use **Support & Updates → Save Logs**. Around the mark, check `game_disk_busy_pct` and `cache_disk_busy_pct` in **hardware sample** and **drive sample** lines. BUNT samples about once per second while frames arrive, even with F1 hidden. `disk_interval_ms` shows how long the sample covers, including gaps between frames. On a shared drive the two fields describe the same activity.

Look for sustained high activity together with rising `disk_ms_per_read` and `disk_read_queue` for the affected drive. Compare those times with file reads or cache work in **slow storage request**. If reads stay quick while queue or decode time grows, investigate those stages first. A busy drive alone cannot identify the cause, and a quiet sample can miss a short stall.

The **storage demand** line gives peak submit lock wait and hold times in microseconds. The arrays show low, normal and high queue priorities in that order. Each status counts once, even if the game polls it repeatedly. `bcpack_batches` counts checked batches containing compressed texture work. `bcpack_pending` counts those still pending at the first check. `bcpack_pending_age_max_us` measures the longest time from enqueuing a status to that first pending check. A mixed batch can also wait on reads or other work. Compare **storage slow** and **storage waits** around the same hitch before blaming texture decoding. A pending check alone cannot show when a texture became visible.

The game log records the processor, memory speeds reported by firmware, and the drives holding the game and decoded cache. On Windows, `storage device` includes the model, bus, a media hint based on seek penalty, and the current NVMe PCIe link and startup temperature when available. A shared drive is identified once. Some controllers and virtual or spanned drives hide those details.

On Windows, look for `host GPU` in **Support & Updates → Save Logs**. For example, `pcie_current=Gen3x8 pcie_max=Gen5x16` means the rendering adapter reported PCIe 3.0 with eight lanes at startup and a maximum of PCIe 5.0 with sixteen lanes. Power saving can change the active link speed. An unavailable speed or lane count leaves that reading `unknown`.

- **hardware sample** appears about every five seconds during play and near reported frame spikes. Compare BUNT's CPU share and private memory with system load, available RAM, commit use and limit, and page reads. Private memory uses the private working set where available and falls back to private bytes. Look for changes in CPU performance limits, clocks, temperatures, foreground state and disk read latency or queue length. Each disk includes traffic from all programs on it.
- **slow storage request** shows one slow worker request of at least 100 ms per reporting interval when available. Compare queue, source read, decode, cache and remaining worker time. Check the source first. A memory copy can also have a read time. File reads include OS and scheduling delays.
- **storage waits** still measures the interval from submission to status completion. A status may wait for several requests. Its maximum can differ from the sampled request. To compare runs, repeat the same route in focus with settings and caches unchanged.

Missing readings are unknown. Look for `cpu_c=` in **hardware sample** lines even when F1 is hidden. `hwinfo_thermal_limit` summarizes recognized thermal flags across sensors, which can include other adapters. These samples alone cannot confirm undervolting, cooling problems, or a particular app's memory use.

The additional diagnostics omit app lists, drive serial numbers and paths. The compact sharing ZIP keeps up to five recognized hardware lines from the start of a long log. Review the rest of the logs before sharing. To disable the additional lines, set `BUNT_HARDWARE_LOG=0` in the launcher's Advanced switches and restart. Remove it to restore logging.

</details>

## Building from source

On Windows x64, install Rust through rustup, the MSVC C++ build tools and the Windows SDK with the DirectX Shader Compiler (`dxc`). [rust-toolchain.toml](rust-toolchain.toml) pins the Rust toolchain. The full build also needs Python 3.11+, Node.js 24+, and pnpm 10. Install WebView2 to run the launcher.

The engine and the launcher each build on their own, see [Engine development](#engine-development) and [launcher/README.md](launcher/README.md). The full package with Setup needs more, as follows.

### BUNT Windows build

The package takes DLLs, bundled mods, saves and matching source from a pinned archive, the [runtime](docs/windows-runtime.md), and everything else from this checkout.

From the repository root, run one command in PowerShell.

```powershell
.\build.cmd
```

Setup requires NSIS 3 on PATH, in its standard location or cached by Tauri. You can also set `MAKENSIS` to the compiler path.

Run `target\package\BUNT-Setup.exe`. Setup installs for the current Windows user. It creates Start menu and desktop links to `BUNT.exe` and registers BUNT in Installed apps. Existing shortcuts are left alone. Choose an empty folder with write access because updates and settings live there. Use Support & Updates → Check Updates to upgrade. Running Setup of the installed version again repairs it: `BUNT.exe`, the engine and missing files are put back, and nothing else changes. Close BUNT and the game before uninstalling. Setup removes packaged files and leaves player settings and other new files behind.

For a portable copy, extract `target\package\BUNT-Windows.zip` into a fresh folder. **System → Create Desktop Shortcut** points to `BUNT.exe`. Keep the name `bin/bunt-engine.exe` for mod and graphics profile compatibility.

[The build script](tools/build_windows.py) installs the locked frontend dependencies, and builds the engine, shaders and Tauri app from this checkout. It checks the ZIP by extracting it before replacing the previous output and writes a `.sha256` file beside it.

- The first build gets five pinned assets from the BUNT `runtime-2026.12.30.1` release. It is a private draft, so use GitHub CLI with maintainer access or place all five assets in `target\package-cache\`. The builder checks the SHA-256 every time.
- Local packages use the base version in `version.txt`. Update, Switch Version, release notes, shaders, the optional RX 6000 engine and multiplayer files use BUNT. Independent third-party mods and graphics libraries retain their own distributors.
- After a change to a lock file or to the Rust toolchain run `python -B tools/third_party_licenses.py`. It writes the list of packages in both programs with their licence texts. The packaging tests fail while it is out of date.
- Review the runtime, shader inventory, licenses and source when changing the base. Keep the matching source and license for [Quicksave](tools/quicksave/README.md).

### Windows release workflow

Open [BUNT Windows release](https://github.com/sak0a/BUNT/actions/workflows/windows-release.yml), select **Run workflow** on **main**, and enter a new version such as `2026.12.31.1`. Use a calendar date and a positive build number. The workflow never publishes.

| Mode | Result |
| --- | --- |
| `check` | Verify maintainer access, hashes, and the packaging tests. |
| `build` (default) | Also build and stage the release. The files stay on the temporary runner. |
| `draft` | Build, stage and upload an unpublished draft. Verify each GitHub digest and the target commit. |

Players only need `BUNT-Setup-vYYYY.MM.DD.N.exe`. The update service uses `BUNT-vYYYY.MM.DD.N.zip`, `BUNT-shaders-vYYYY.MM.DD.N.zip` and `SHA256SUMS.txt`. The full package includes the RX 6000 shaders and FasterMP pair with the source patch under `licenses/FasterMP`. Multiplayer only activates when enabled.

Keep the runtime draft separate. Before publishing a stable Windows release, review redistribution rights, [scan evidence](docs/release-scans.md), the ZIP on Windows and Linux, and update and rollback on a disposable install. Mark the release as latest so the launcher can find it. It skips pre-releases, so players would never get the next one. Players read [release/release-notes.md](release/release-notes.md), bring it up to date first.

### Engine development

For engine and CLI work alone, the original Cargo commands still work. The executable is `target\release\bunt-engine.exe`.

```powershell
cargo build --locked --release -p bunt-engine
cargo test --locked -p bunt-core -p bunt-gpu --lib
```

For [Tauri development](launcher/README.md) use the separate frontend workspace.

### Versioned Windows packages

For a tagged build, supply the numeric version. The script writes the version into the ZIP and validates the package locally. It does not publish anything.

```powershell
.\build.cmd --version 2026.12.31.1
python -B tools/check_release_zip.py target/package/BUNT-v2026.12.31.1.zip --tag v2026.12.31.1
```

The ZIP has three small files for updates from versions that still had the Classic launcher, `jaxe.ps1`, `jaxe Launcher.cmd` and `bin/jaxe.exe`, which is a text and no program ([why](launcher/src-tauri/src/updates/former.rs)). `BUNT.exe` deletes them, and Setup leaves them out.
Follow the [managed Kerosene build instructions](release/kerosene-patched/README.md) to stage its matching menu, patch and notices.
Use the same check for NVIDIA 4 GB prereleases with `--tag nvidia-v<version>`.
The check compares the tag, ZIP name and extracted `version.txt`, then verifies the
launcher, engine, D3D12 runtime and shader layout. Run it on Linux too to catch
packaging differences between platforms.

Before publishing each patch, [scan the final download](docs/release-scans.md).
Review every detection and disclose the results. A documented false positive does not block publication. Keep the release in draft for credible threats or incomplete checks.
Include the VirusTotal report link, dated results, SHA-256 and a PNG summary when available.
Leave the repository README and engineering guides out of the playable ZIP. Keep third-party notices, licenses and the required Quicksave source and build instructions.

[CPU and storage](docs/cpu.md) · [Shaders measured on an RX 9000](docs/measured-shaders.md) · [RDNA 4 rendering](docs/rdna4-rendering.md) · [Findings from Linux](docs/linux-findings.md) · [Replacement shaders](shaders/replace/README.md) · [GPU captures](tools/gpu-capture.md) · [Tauri launcher](launcher/README.md)

## Reviewing pull requests

Open the source checkout in Codex and say `process prs`. The [PR review skill](.agents/skills/bunt-process-prs/SKILL.md) ranks open performance PRs, including drafts, by potential out of 10. It checks the measurements and gives each change a separate merge verdict. Try `process prs, read-only, no tests` for a report using existing evidence, or `process launcher PRs` to change the scope. GitHub writes require separate authorization.

## Credits and licensing

BUNT is a modified version of [Jaxe](https://github.com/JaxeMaster/Jaxe) by JaxeMaster and contributors and is distributed under the [GNU GPL v3.0 or later](LICENSE). Credits of Jaxe are kept. Code and findings from other projects are named at the file or in the commit that brought them. The launcher window takes its structure and parts of its backend from [vicity](https://github.com/saka-at/vicity) (GPL-3.0-or-later). Its icons and background photos are listed in the [launcher’s README](launcher/README.md).

[SavageCore's Quicksave](https://github.com/SavageCore/larp-quicksave/tree/060db202b3c075bfaa29736169e29849717a7f9a) and the Jaxe adaptation use GPL-3.0-or-later. Packages with the mod include its license, source and build instructions under `licenses/quicksave`.

Third-party components retain their own licences, including Intel XeSS, AMD FidelityFX, OptiScaler and the mod menus. [CREDITS.md](release/CREDITS.md) lists what BUNT added to Jaxe and whose work that is. The package has it too, with the licence texts in `licenses`.

- **NVIDIA mesh shader warmup** draws on [VODKA](https://git.vodka.build/skuza/vodka/releases/tag/v0.9.0). `skuza-oss` added [memory checks before preloading](https://git.vodka.build/skuza/vodka/commit/7240810e0fadaf8247d2bd959f243448bcc8fce9) and `skuzadev` [delayed optional work while keeping requested jobs eligible](https://git.vodka.build/skuza/vodka/commit/0585b4086b34ce767e0e2e16274ddab240ceba9a). Jaxe uses its own [512 MiB per compile estimate](crates/bunt-gpu/src/pipeline/compile.rs) to decide when to wait for the first draw.
- **Texture streaming** uses Sergey Aksenov’s [fast-bcpack](https://github.com/SergeAx/fast-bcpack), based on Ahmet Dedeler’s [bcpack-rs](https://github.com/Ahmet-Dedeler/bcpack-rs). See the [decoder notices](release/fast-bcpack-notices.md).
- **Ultrawide support** integrates [VI-Ultrawide by PicaroDL](crates/bunt-ultrawide/README.md) under the MIT licence.
- **PS5 Pro graphics** use the preset selector identified by Hufflez and documented in [PengVIn](https://git.gtahub.st/Panzanella/PengVIn/src/commit/709744f53c56551fbba6647fec31e7b763bd25b0/crates/pengvin-game/src/console_preset.rs) and [VIne-xmem](https://git.gtahub.st/Wellearned/VIne-xmem/src/commit/75244757e6ed9692b555bcf55261f839f03e1c36/crates/victory-loader/src/console_preset.rs).

### Community mods

Prone Firing v1.0.1 ships with its license and attribution in `preinstalled\AddProne.zip`. Its original source link is offline. The links below document the earlier projects. BUNT installs the other eight mods from their authors’ releases.

**Leonida Exchange** changed licenses after v1.3.3. If you already have the current release, choose **Update** once to restore missing notices. While the mod is active, look in `bin\LeonidaExchange\licenses`.

| Mod | Author | License |
| --- | --- | --- |
| Prone Firing v1.0.1 | StuartVoid, from the prone work by [Zyder](https://github.com/65tiankehan/worldsmith-prone-firing/tree/68bdaecee1666aa8b6d91435519730c8a2c15c7f) and worldsmith by [worldsmithh](https://git.gtahub.st/WorldSmith/WorldSmithTrainerVI/commit/ef4f3ca9a1dccbc6b03efbc39118f0f6408de1dc) | GPL-3.0-or-later |
| [VI Emotes](https://github.com/skicarver522/VI-Emotes) | skicarver522 | MIT |
| [The Contractor by ZazaTsar](https://github.com/ZazaTsar/the-contractor) | ZazaTsar | GPL-3.0 with additional terms |
| [Protagonist Swap](https://github.com/Sweet-Victory/protagonist-swap-mod) | Sweet-Victory | GPL-3.0-or-later (code) |
| [Leonida Exchange](https://github.com/Geovannisz/leonida-exchange) | Geovannisz | [Community License 1.0](https://github.com/Geovannisz/leonida-exchange/blob/v1.4.1/LICENSE) from v1.3.4 · MIT through v1.3.3 |
| [PandaMart](https://github.com/Leering/PandaMart) | Leering and contributors | See its [notices](https://github.com/Leering/PandaMart/blob/HEAD/PandaMartDLL/NOTICE.txt) |
| [ViceNet](https://github.com/trevaun23/ViceNET) | trevaun23 | MIT |
| [Vice Hustling](https://github.com/Sylvester404/VICEHUSTLING) | sylvester | CC BY-NC 4.0 |
| [ViceGarage suite](https://github.com/vicegarage/vicegarage) | vicegarage | MIT |

### AMD-NR

[AMDNR (Adaptive Motion & Depth Neural Renderer)](https://github.com/3zwr1/AMD-NR---OptiScaler) is an independent GPL-3.0 community project. All credit goes to its author, **3z**. BUNT’s developers did not write or bundle AMDNR. When requested, the launcher downloads it unchanged from the author’s GitHub releases.

Neither project is responsible for the other or for what players run with either. Please direct AMDNR questions, bugs and support requests to [its own project page](https://github.com/3zwr1/AMD-NR---OptiScaler).

Neither project is affiliated with or endorsed by AMD, NVIDIA or Intel. AMD, Radeon, FSR and other names are trademarks of their respective owners and identify the hardware and features discussed here.

[Back to the start](#play-in-five-steps)
