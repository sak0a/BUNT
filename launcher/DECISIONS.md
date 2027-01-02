# Decisions of the launcher

BUNT's launcher was ported from the PowerShell launcher `jaxe.ps1`, which came with BUNT until January 2027 and is still
Jaxe's. This is what was decided on the way, with the reasons, and what is still to be checked on Windows.

## Command line and environment

`src-tauri/src/cli.rs` reads the parameters the way PowerShell does: any case, `-Name:value`, unique beginnings. One it
does not know is an error.

| Parameter | What it does |
|---|---|
| `-NoGui` | Starts the game with the saved settings, without a window |
| `-Tune <fps>` | Runs Tune for that frame rate, always without a window |
| `-Benchmark` | With `-NoGui`: runs the benchmark preset |
| `-PreviewLaunch` | With `-NoGui`: prints what Play would start |
| `-SaveIdentity <name>` | Picks a save profile, and keeps it |
| `-PortableSave Export\|Restore` | With `-NoGui`: moves a save out or in |
| `-IrradianceLimit` | Lighting experiment, needs `-NoGui` |
| `-Rx6700Test`, `-MeshGuardTest`, `-MeshLaneTest` | Engine tests on AMD cards |
| `-AfterProcess <id>` | With `-NoGui`: waits for that program to end first. The engine starts F10's restart with it |
| `-DefaultTheme` | Turns off the theme of your own that is on, and keeps its file. For a theme that hides the window |
| `-PlainWindow` | The same, and a window without the graphics card's help and with browser files of its own. For one that stays empty |
| `-Mcp Layout` | Separate layout catalog and reviewable Play drafts, in `layout_bridge.rs` |
| `-Mcp Read\|Settings\|Play` | Serves coding assistants over standard input and output, see [MCP.md](MCP.md) |

`JAXE_LAUNCHER_READY` names the event that an updated launcher sets once its window is up (`updates/ready.rs`), and
`JAXE_REPORT_URL` another address for reports.

This launcher is a program with a window, so a command prompt does not wait for it. A script that needs the end or the
exit code starts it with `start /wait` or `Start-Process -Wait -PassThru`.

## When the window does not come

There is no second launcher to open, so this one helps itself (`rescue.rs`):

- **No WebView2**: a box of Windows, with Microsoft's page for it and *Play without the window*. An update to this
  version on such a PC is taken back by the version before, which only says that no window came. So the reason opens in
  Notepad.
- **The page does not come** within 12 seconds: a box that offers the plain window, a start without one, or to wait. The
  page may still come behind it. After an update the program ends itself after 30 seconds without a page, before the
  version before puts its own files back.
- **Blocked or damaged**: nothing in the program can help. The Setup of the same version puts `BUNT.exe` and the engine
  back. Smart App Control lets no unsigned program through, and no way around it is offered.

## Updates from a version with the PowerShell launcher

`updates/former.rs` has it all in one place. Their updaters need `jaxe.ps1`, `jaxe Launcher.cmd` and `bin\jaxe.exe` in
the ZIP. The first two are stand-ins that only open `BUNT.exe`. Its first start deletes them and the other starters, if
their content is ours, after every shortcut to them opens `BUNT.exe`. A shortcut that cannot be written keeps them until
the next start. The finished engine for RX 6000 starts `jaxe.ps1` beside the saves for F10's restart, and the name is
fixed in it: `start/restart.rs` keeps a script there while that engine is the one in use.

## Tester login

The launcher uses BUNT’s Worker for feedback, crash uploads and Fluxer tester login. The Worker checks the BUNT Tester
role. Its OAuth client secret, bot token and webhook URL are Cloudflare secrets. The [relay
guide](../tools/report-relay/README.md#tester-login) describes setup and the launcher protocol.

- The launcher never shows the key and never asks for one. Rust holds it; the window gets the name and whether someone
  is logged in.
- Every call to the relay comes from Rust, with the User-Agent `jaxe-launcher/<version>` and no `Origin` header.
- The redirect goes to `http://127.0.0.1:<port>/callback` on the first free port of 28461, 38461 and 47861. These are
  registered with Fluxer: keep them.

1. `GET /v1/login` gives `authorize` and `client_id`, or `login_off`.
2. Listen on 127.0.0.1 and open `authorize` in the browser with `response_type=code`, `scope=identify`, the redirect, a
   random `state` and a PKCE `S256` challenge. Ignore requests without that `state`. Give up after five minutes.
3. `POST /v1/login` with `code`, `verifier` and `redirect_uri` gives `key` and `name`, or `not_tester`, `bad_login`,
   `too_many_logins`, `fluxer_failed`, `login_off`. Allow it 40 seconds.
4. Save `TesterKey` and `TesterName` to `jaxe.ini`. Send the key as `X-Jaxe-Tester` with reports. `bad_tester_key` means
   that the login has ended: a login (`jxt_fx_...`) is then removed, a key that was typed into the earlier launcher
   stays. Logging out also calls `POST /v1/logout`.

A key is attached only when the destination is the launcher's built-in relay.

## Quality levels and Console match

Both are data in `schema/settings.json`, which has no room for the reasons:

- `quality.rows`: what a row that says *Profile* stands for once *Quality* is not *Auto*, the same on every card.
  `picks` are Low, Medium, High and Ultra. `console` is what the title sets itself on a Series X; `default` in `picks`
  leaves the row to the title. High is the better of the console's picture and of what a strong card gets on Auto, and
  no row goes down from one level to the next (`tests/quality.test.mjs`). A level never touches the size, the upscaler,
  the frame rate or frame generation.
- `costs` is empty where nobody measured it. `memory` is video memory with nearly no time.
- `held` keeps a row of Ultra at High's value, because the last step makes the picture no better. Both were seen on an
  RX 9070 XT at native 1440p: *Texture filtering* looked the same for 2.4 of 54 FPS, and with *RT sun shadows* on high
  the shadow in hair is missing against a low sun, for 2.2 FPS and 480 MiB. The window says so (`quality.held.*`).
- *Ray tracing* (`RayLevel`) goes beyond the level and is no row of it: a level is the same picture on every card, and
  this costs too much for most. *With the level* sends nothing. *PS5 Pro* sends `JAXE_RAY_TRACING=pro`, which gives the
  title the three traced shadows of its own PS5 Pro preset: sun and lamps at high, far lamps on. It is not *Console* at
  PS5 Pro, which also brings other detail, bounced light at high and the sun's shadow maps at low. The engine puts the
  three before the title's settings file, so *RT sun shadows* keeps its saved pick and shows high. The fault in hair
  above was seen with the sun at high and the lamps as they were. Whether it goes with the lamps at high too is to be
  seen on a PC before this is released.
- `Finest` is understood and not offered: bounced light at high from probes half as far apart
  (`JAXE_RAY_TRACING=finest`). To offer it, add it to `choices` and its sentence to `help.RayLevel`.
- A setup saved before this row was there loads as *With the level*, whatever is picked now (`play/slots.rs`).
- `unread` are rows that do nothing. The two ends of `grass_lod` and of `volumetrics_quality` gave the same picture, the
  same times and the same count of draws over several starts on an RX 9070 XT. They are on no page and in no level; what
  a player saved for them stays in `jaxe.ini`.
- *Texture sharpness* is in no level yet: the console's sharper textures wait for picture pairs on a PC. Then it gets
  `Soft`, `Soft`, `As on the console`, `As on the console`.
- `consoleMatch` is the Series X without an upscaler, generated frames or a limit. It is no fifth level: one button sets
  all of it, and another brings the player's settings back. [docs/console-match.md](../docs/console-match.md) has what
  stays different.
- Auto goes by the card (`src-tauri/src/launch/picture.rs`). For strong cards, sun shadows, local shadows and
  reflections at medium and a texture distance of 1.5 were the tested picks of victory-bogdy V2.4 on an RX 9060 XT. For
  low ones, global illumination stays at medium, where testers saw no flicker.

## Decisions to keep

- `jaxe.ini` can come from any earlier version, also from `jaxe.ps1`: the same keys, defaults, spellings and aliases.
  Lines this launcher does not know stay as they are.
- Old values are tidied in memory, and only what changed is written, so opening the launcher changes nothing in an
  existing file. Without a file it makes a complete one.
- What another program saves in `jaxe.ini` shows in the open window.
- A `jaxe.ini` without a byte-order mark is read as UTF-8 when it is valid UTF-8, else in the system's code page. The
  next save adds the mark.
- A key that is missing from the file is only added when it is changed.
- When `jaxe.ini` cannot be read, nothing is started or saved from defaults. The window says so and goes on by itself
  once the file is free. Until then it shows what it last read, or the defaults if it never could.
- When a change could not be saved to `jaxe.ini`, Play and everything else that works with the settings or changes
  them does not run, and neither does any job: the window would show other settings than the game gets. It says why,
  and *Try again* is above the page. Only what `WITHOUT_SETTINGS` in `src/shell/actions.ts` lists goes on: looking
  something up, opening a folder or a page that no setting decides, changing the mods' order or a setup's name, which
  have files of their own, and turning a theme of the player's off.
- XeSS and ANR files that a pick needs are downloaded at Play without a question. The AMD-NR packages ask first.
- Only the switches the launcher sets reach the engine. `JAXE_*` variables of the launcher's own environment are
  removed; the summary and the preview ignore them too. Only `JAXE_ADAPTIVE_FSR`, `JAXE_ALIAS_SHARE`,
  `JAXE_BATCH_SIGNALS`, `JAXE_BC7_DISK`, `JAXE_COPY_SHARED_BUDGET`, `JAXE_DYNAMIC_ASYNC`, `JAXE_FED_HEAP_HIGH`,
  `JAXE_FOG_DEFAULT`, `JAXE_GROUP_BARRIER_LISTS`, `JAXE_MIP_SAMPLE_SHADER`, `JAXE_MIP_TILES`, `JAXE_NATIVE_RENDER`,
  `JAXE_PREPARE_AHEAD`, `JAXE_RDNA4`, `JAXE_RECENT_PIPELINES`, `JAXE_RELAY_COPY_QUEUE`, `JAXE_RETAIN_GEOMETRY`,
  `JAXE_ROAD_GRADIENTS`, `JAXE_SMEM_VEC`, `JAXE_SPARSE_UNMAP_BATCH`, `JAXE_TRANSFER_LANES`, `JAXE_TRANSLATE_DEMAND`,
  `JAXE_UPSCALER_BIAS`, `JAXE_VRR_HZ` and `JAXE_WORLD_LIGHTING` are taken over from there. A benchmark with one of them
  is no standard run.

### What the player can notice

- **Jobs.** Long work shows in the dock with a progress line and *Cancel*, not in windows of its own. Messages that need
  no answer are short notices.
- **Play page.** The game folder is picked, not typed. The page file button is in the hardware card.
- **NoExcuse-SR.** Its mode counts as changed only while NoExcuse-SR is picked, as the row is hidden otherwise.
- **Everyday settings.** The Play page also has the rows for resolution, upscaler, upscale quality, frame rate cap,
  frame generation, the F1 overlay and the startup screens. They are the rows of *Graphics* and *System*, not copies:
  one value, one set of rules, and a change in one place shows in the other. *Upscale quality* says why it is off while
  the upscaler is Off or Game, there and on *Graphics*. A theme hides the group with `layout.everyday`.
- **Graphics.** The rows of *Graphics*, *Detail* and *Frame generation* are one page with a bar of parts: Quality,
  Display, Upscaling, Detail and, closed, Expert. So are some rows of *System* and *Play*. `schema/window.json` says
  which. The levels have a card of their own there and on Play.
- **What *Profile* stands for**, which reads *By level* or *Auto*, is the value in the *Now* and *Default* boxes of the
  help, with that word small below it: *Textures*, "Full". The controls have it too, "Auto: 1440p". It comes from the
  plan of a start with these settings on *Profile* (`launch/facts.rs`), and changes nothing. Where the launcher leaves
  the detail to the game, it is what the engine reads in the game for that console, measured with game version 1.0.2.1
  (`GAME`). One not measured yet says "the game's own value". *Draw distance* scales the detail distance on top of it,
  and is not in the number. A slider that leaves *Auto* starts at the profile's value, not at its first step.
- **Reset.** *Reset tab* and *Back to default* also turn an ultrawide size off.
- **Files of the player** are kept: changed VISE scripts in `bin\yours\scripts`, a foreign `ViceHook.dll` in
  `mods\yours`. A DLL of the player in the place Neural Rendering needs, such as a ReShade `dxgi.dll`, stays, and the
  game starts without Neural Rendering and says so.
- **Everything or nothing.** Replacing saves, moving the shader cache, installing packages and updating either finish or
  put back what was there, also at the next start after a crash. `<install>\cache-move.json` and `.jaxe-update` record
  such work.
- **A slot that never finished a save** is no slot. The engine writes a version as `v<n>.new` and names it `v<n>` at the
  end, so a crash or a full disk during a slot's first save leaves a folder without a version, in which the game finds
  no save either. The other slots are backed up, offered and exported, and saves of another launcher with one are listed
  and imported. A folder with versions of which none is complete still stops them. A slot that lost all its versions
  some other way looks the same, so the backups that still hold it are replaced by newer ones over time, as long as
  another slot is good.
- **What a save is.** *Restore Save Backup* and *Import Saves from Other Launchers* show for each story slot the title
  of the game's load menu, the completion, when it was saved and whether it is the autosave, read from the first 0x170
  bytes of the save. A save that does not say shows the names of its slots.
- **Stricter with what comes from outside.** Zips with links, names twice, names outside the folder or too much in them
  are refused, and so are multiplayer files without a checksum. Links inside imported saves are refused.
- **Advanced switches** that name a file, a folder or an address need confirmation in a Windows dialog. Press Enter
  or F5, or leave the box to finish editing. A partial name, an empty assignment or a single letter that could start
  a drive path waits too. Cancelling stops Play and keeps the last saved value. Other settings save first.
- **During a start** the settings are locked. What another program saves meanwhile counts for the
  next start.
- **Graphics driver**: Jaxe can run the game with RADV from `bin\radv`. BUNT does not offer it or start anything from
  there. A RADV that Jaxe saved in `jaxe.ini` is DX12: the summary says so, and the next Play from the window tells the
  player once and saves DX12. With `vulkan_radeon.dll` and `d3d12.dll` in `bin` itself it does not start the engine:
  Windows would load them in place of DX12.
- **Benchmark** is part of the launcher, not of a hidden script, so *Cancel* ends it. `-NoGui -Benchmark` returns when
  the lap has ended, not when it has started. It does not take over F10 changes, and a lap plays without them. That
  includes the fog resolution and Rain Fix, which the launcher does not write: a pick there stands above
  `JAXE_FOG_DEFAULT` and `JAXE_RAIN_FIX`.
- **Benchmark report**: beside `result.txt`, which stays as `bench-watch.ps1` writes it, a run leaves `report.json` and
  `report.txt` with figures from the time of every frame, as `.agents/skills/jaxe-performance` defines them, and without
  folders or the names of the PC and its player. The window shows the report in place of the lines of `result.txt`;
  `-NoGui` shows those lines as before. A lap that still compiled shaders is marked and does not decide about CPU
  balancing. The same goes for a run with Debug Mode, *Crash data* or one of the switches that measure or trace,
  whatever its value, as `compare.py` has them: `result.txt` then says so in the place of the decision, a line that
  `bench-watch.ps1` does not write. Of a switch with a folder, a list or another value that is not plain, the report has
  the name alone.
- **Benchmark history**: *Benchmark History* under Play → Benchmarks and in a report, lists the runs under
  `logs\bench-*`, newest first, with the chart of a run's frame times. Two clean runs of the same route can stand side
  by side, with what differs between them, and which switches could not be compared as the reports have only their
  names. Every start has some of those, such as `JAXE_CACHE_DIR`. It only reads: a folder from before the report shows
  the lines of its `result.txt`. A run is not listed until it is scored.
- **Tune** saves only its own settings, and *Undo* takes them back. When the report opens, the progress bar shows
  the outcome, including when a step ended early.
- **During Tune and the benchmark** the window goes into the task bar and is not hidden: *Cancel* is in the window only.
  It takes the focus from nothing; the player who wants to give up brings it to the front. The dock names the step, how
  many there are at most, and what it is doing. An ordinary Play hides the window as before.
- **One backup of the saves for a Tune**, before its first step, or before the next one when that failed. With one at
  every step and three kept, a Tune of three steps would leave none from before it.
- **A step of Tune whose game ended by itself, or that was not in the world for 100 seconds within 7 minutes, cannot
  win.** Tune stops there, saves nothing and says which of the two it was.
- **The games of Tune and the benchmark end with the launcher**, also when that is ended in the Task Manager, and with
  them what they start from the moment the launcher has them, such as a game that starts again in its own place. A
  game the player plays outlives the launcher as before.
- **Reports** also hide `TesterName`, and no value next to another escapes being hidden. *Capture extra GPU data* is a
  question of its own. *Cancel* also ends an upload. A crash whose question was not answered is asked about again, and
  so is one whose sending or saving was cut off: by closing the launcher, or by *Cancel* at the question about GPU data.
  *Cancel* once either has begun is final.
- **Native Mochi** is not offered. Since 22 December 2026 GitHub blocks the repository with its runtime (HTTP 451, a
  DMCA notice), so nobody can download it any more. A saved `AmdNrQuickNr=Native Mochi` stays in `jaxe.ini`, in setups
  and in exported files. It counts as Off, also when its files are still there; the row and Play say so. *Mochi* through
  AMD-NR comes from another repository and stays.
- **Updates** restart this launcher. An interrupted one is taken back or finished at its next start.
- **Glass**: the window has a look of its own, in all seven colours. *Windows* with light apps, and light themes of the
  player's, have solid panels and no photo. `Theme` and the game's own menus are as before.
- **Themes of your own**: JSON files in `%LOCALAPPDATA%\jaxe\themes` ([THEMES.md](THEMES.md)). `jaxe.ini` keeps the
  built-in theme they start from. A theme can only show pictures it holds itself. New `css` or layout, or text nobody
  can read, goes back after 15 seconds unless the player keeps it. The gamepad does not reach that question or the
  editor.
- **Add Mod** on the *Mods* page, or a `.dll`, `.asi` or `.zip` dropped on the window, adds a mod of the player's own to
  `<install>\mods`. While a file is dragged over the window a sign says what dropping it does. Windows blocks a drag
  from Explorer onto a launcher that was started as administrator; the button still works there. The launcher takes only
  copies: the drop target of `wry` leaves the answer to a drop open, which a program could read as a move and delete its
  file, so `src/window/files.rs` takes its place. The file is copied to `<install>\addons\jaxe-mod-add-*` first and
  shown with its size, version, product and SHA-256, and with what it would replace; it is added after a tick and a
  click, whole or not at all, and never while the game runs. Files of VISE, Kerosene, multiplayer and the catalogue's
  mods, `quicksave.dll` and `order.ini` are refused, and so are mods the order cannot name (with `=` or `,`, or with
  `#`, `;` or a space at the start), names with letters that cannot be seen, and zips more than 32 folders deep.
  `mods\order.ini` stays the only switch: nothing is moved to a folder for mods that are off.
- **Installed mods** on the *Mods* page lists the files of the three folders the engine loads from, with a switch and a
  delete button for the player's own, and a search once there are six. The switch is the mod's rule in `mods\order.ini`
  and leaves the other lines and the remarks. The first switch of a mod without a rule writes one for each mod that has
  none, so that they load in the same order as before. The list says why a mod does not load: one it needs is off or
  missing, a file of the same name comes first, or the engine cannot read the order. Mods that Jaxe puts there itself
  have no switch here: theirs are above. Neither has one that `ViceHook.dll` loads or that a file of the same name
  hides, which can only be deleted. The list looks again when the page opens and when the window comes to the front.
- **Find mods** on the same page is a list to search of mods that Jaxe does not install (`schema/discover.json`). It
  opens a mod's page on GitHub in the browser and downloads nothing.
- **Delete Mod** also removes what came with a mod that was added here (`Foo.ini`, `Foo\`), after the question named it.
  `<install>\addons\added-mods.json` has the record. A file that several added mods came with, such as a library, stays
  until the last of them goes. A new version with the same `.dll` and `.asi` files takes the old one's place. One that
  brings others too counts as another mod, and is refused while the old one still has a file of its own (`Foo.ini`) that
  it would replace: delete the old one first. An entry whose mods are gone keeps no other mod from being added, and goes
  when the record is next written. A record that is damaged is kept as `added-mods-damaged-*.json` then.
- **Keys and buttons** are changed on the *Controls* page. The names of the keys, the standard keys, the places of the
  file and its older versions are the engine's (`gameinput/mnk.rs`, `padcfg.rs`), and the tests read them from its
  source. A change touches the line of its action and nothing else. The page offers only what the engine acts on: no
  mouse button for a stick, no wheel for a key that is held. The game reads the files once at its start and writes them
  from F10, so nothing is changed here while it runs. A file the engine refuses is repaired on request, with a copy
  beside it. In an old file without a Camera line, Controls keeps the engine's key order when it moves Ctrl to crouch
  and R to reload. It keeps the player's comments and the positions of keys left in place, even on an edited action.
  Pressing French comma or M records its position in F10's `jaxe-scan` comment (Refs #682). Replacing a key drops that
  key's old position. Picking a plain M from the list leaves it without a position. Older engines ignore the comment, so
  either key can still act there.
- **Search** puts the best hit first and no longer keeps the order of the pages: a word in the name before one in the
  help, a whole word before a part of one. `RT` or `AF` is no longer found inside other words. A setting is also found
  by its key in `jaxe.ini`, the labels of its choices, the switches it sets and names players have for it
  (`src/state/entries.ts`), and so are the cards of the Play page and the rows of the switches guide, which opens there.
- **A program an RTX 50 was lost with.** When the engine's failure names mesh program `6ce785f9a3e65af2` (`rtx50.rs`),
  the launcher asks after the crash, once its question about the crash is answered, whether to leave it out: a *Yes*
  puts `JAXE_LEAVE_OUT=6ce785f9a3e65af2` into Advanced switches, where it can be taken out again. Part of the picture
  goes with it and nobody has shown that it helps, and the question says both. Nothing is left out without the *Yes*.
  After it the shader heap is not offered as well, so that the next game tells about one change. In `reports/crash.rs`.
- **NVIDIA shader heap.** On a PC whose graphics card is NVIDIA's, the Fixes page and, when it is known, the hardware
  card show what the driver has for the game's shader heap: not set (the driver's 512 MiB), set to so many MiB, or
  unknown. A button sets it to 2048 MiB and another takes that back, each after a question that says what changes, that
  Windows asks for administrator rights and how to undo it. The same question comes after a crash in which the driver
  stopped the game, once the player has answered the question about the crash, while the heap is below 1024 MiB, and
  never with `-NoGui`. Nothing is set without the player's click, and nothing happens at Play. All work on the driver is
  the engine's, `jaxe.exe nv-profile` (`apps/jaxe/src/nvprofile.rs`): the launcher reads its lines and takes whatever it
  does not know for unknown, for which it offers nothing. 2048 is the size the engine's own advice names
  (`advisor.nv_heap_fix` in `locales/en.json`). Whether it helps with crashes is not verified, and the launcher says so.
  A `jaxe.exe` in a driver profile that is not the launcher's is left alone, because `--remove` would not take a change
  to it back. An engine without `nv-profile` shows nothing. In `fixes/shader_heap.rs`; the helper is kept out of the
  list of running games in `process.rs`. While Windows' administrator question is open, the launcher does not notice a
  game that something else starts.
- **Coding assistants** can use this launcher: `-Mcp` makes it an MCP server without a window ([MCP.md](MCP.md)). It
  changes settings by the rules of the window, reads logs only through the redaction of reports, and saves no switch
  that names a file, a folder or an address, as there is nobody to ask.
- **Gone with the PowerShell launcher**: the built-in translated notes of the 2026.12.09 releases, the archive with an
  engine of its own for `-IrradianceLimit`, typing a tester key by hand (one that is saved goes on working), and
  `-Classic`.
- **Kept although it is odd**, because installs have such files: the recipe of a start has `System.Object[]` where its
  add-ons should be, so changed add-ons do not stop *Resume Previous Launch*.

### Known limits

- An OptiScaler DLL that an earlier version left without its mark (closed at the wrong moment), of a version no package
  has any more, counts as the player's. The message names the file to remove.
- A running game is found by the name `jaxe.exe`. With two installs, one can follow the other's game and ask
  about a crash of it.
- An install in a folder with a path of about 260 characters cannot start the game.
- While Windows' own question about a file that is in use is open, *Cancel* does not end *Delete Mod*: answer Windows
  first. Its *Cancel* leaves the file as it is.

## Checks on Windows

Ticked: done on 25 December 2026 on one Windows 11 PC with one screen at 100 %, with made-up installs and small programs
in place of the engine. The rest needs the real game, a mouse, or another PC. Use a **copy** of an install and of
`%LOCALAPPDATA%\jaxe`. Tick what works, and note what does not in an issue.

**First of all**

- [x] `pnpm test` and `cargo test` in `src-tauri`. This also runs the tests only Windows has: junctions, files held
      open, replacing a running program.
- [x] `pnpm tauri build --no-bundle`, then start the program in the copy of the install. Close, minimise, maximise and
      restore the window. All pages in English and German, down to 680x440 and with *UI scale* at 150 %.
- [ ] Move, snap and resize the window with the mouse, also at 150 % and 200 % scaling and with a Windows contrast
      theme.
- [x] Close and reopen: same place and size, also after closing it maximised. A place outside the screen is corrected.
- [ ] The same on a second screen with another scaling, and after that screen is gone.

**This PC**

- [ ] Graphics card, memory, processor and *Details* on other PCs: NVIDIA, Intel, two graphics cards.
- [ ] Resolution on Monitor on a scaled screen, and HDR on Auto with Windows HDR on and off: the summary and
      `JAXE_HDR` in *Copy Launch Info* say so. Paste that text into an editor.
- [ ] On a Radeon RX 400 or 500: Play shows its own profile with a badge; picking *RX 6000* and then it again gives
      `Profile=Auto`. With `JAXE_POLARIS_AUTO=0` it is Series X. F1 shows *Legacy*.
- [ ] On a Radeon RX 9000: *Preview Launch* has the held switches left out or at 0.
- [ ] Set the page file: refuse the administrator prompt once, accept it once, compare with Windows' own dialog.
- [ ] Close the launcher during "Checking...": no `jaxe.exe` stays.
- [ ] On an NVIDIA card: *Fixes* shows *NVIDIA shader heap* with the state `jaxe.exe nv-profile` prints in `bin`, and
      the hardware card has its chip, except for *Unknown*. *Set to 2048 MiB*: say No to the launcher once, No to
      Windows once, then Yes to both: `nv-profile` prints 2048 MiB, NVIDIA Profile Inspector shows the profile "Jaxe
      (shader heap)", and the launcher never showed the game as running. *Remove* brings "in no profile" back. With
      `jaxe.exe` added to a profile of your own in the NVIDIA app, the card offers nothing. After a "device removed"
      crash the same question comes once for that crash, and not when the heap is 1024 MiB or more. On a PC with a
      Radeon or Intel card none of it shows.
- [ ] Discord: "In the launcher", then the game, then "Crashed" after a crash. Close and reopen Discord.
- [ ] A gamepad moves through the pages while the window is in front, and does nothing beside a game.

**Starting the game**

- [x] With a program in place of the engine: its switches, arguments and folder, the exit code in
      `logs\launcher\play-history.csv`, F10 changes taken over, a restart from F10, and a launcher closed and opened
      during the game.
- [ ] Play: the window hides and comes back at the end; `logs\launcher\play-history.csv` has the exit code.
- [ ] Type `JAXE_LOG=C:\x` into Advanced switches: one question from Windows at Enter, none while typing. *Cancel* takes
      it back.
- [ ] Pick FSR or XeSS after native TAA, then change TAA in F10. Check the next start and reverse the order of edits.
- [ ] Change settings in F10 and end the game: the launcher takes them over. Restart from F10: the window follows the
      new game, without a crash question.
- [ ] Set the engine to *RX 6000 build* and play. A DualSense: the notes list `JAXE_SDL_PATH`.
- [x] `-NoGui -PreviewLaunch` in a command prompt, Windows PowerShell and PowerShell 7: output, waiting and exit codes.
      `-NoGui -Benchmark` and `-NoGui -PortableSave Export` once each.
- [ ] `start "" /wait BUNT.exe -NoGui` with the game, `-Tune 60`, and a start from a shortcut.
- [ ] During Auto Tune, bring the window forward and cancel a step. Check that the job stops.
- [ ] Tune at 60 fps from Play: the game closes after each step; check the report, the saved settings and *Undo*. Close
      the launcher during a step. Run the benchmark, and cancel one.
- [ ] During a step of Tune and during the benchmark the launcher is in the task bar and the game keeps the focus.
      Bring the launcher to the front and press *Cancel*: the game ends. End the launcher in the Task Manager during
      a step: the game ends too. End the game in the Task Manager during a step: Tune stops, says so and saves nothing.
      After a Tune, *Restore Save Backup* still lists two backups from before it.
- [ ] With *Frame rate in background* at 15, another window in front does not slow down a step of Tune or a lap. The lap
      is reported as one that lost the focus.
- [ ] Benchmark: click another window during the drive. The result says that the game was not in front.
- [ ] Fixes, on a Radeon card: *Try next game*, play, keep it, play, undo it.

**Files**

- [ ] Saves: import a folder, a zip and another install; restore a backup; make a save profile and
      use it. A junction inside an imported folder is refused.
- [ ] Saves: after playing, *Restore Save Backup* shows for each story slot what the game's load menu shows: title,
      completion, time (in local time) and which one is the autosave. Add an empty folder `SARC0009~x` to the account's
      folder: Play still makes a backup, which is listed, and the game starts.
- [ ] In Mods, try PandaMart with a mods-only release and VISE 0.9.7, then v8 with 0.9.8. Check the phone shop,
      saved settings and the warning for an old phone DLL. Try Vice Hustling with and without Luau. Compare the deployed
      versions in Save Logs. Lock a VISE loader and check multiplayer stops, then release it and retry.
- [ ] After a Windows download block, restart and check there is no automatic retry until a manual replacement succeeds.
- [ ] Mods: update each add-on; the game must be closed for it. Start twice with VISE, Kerosene,
      multiplayer and mods on: the second start downloads and replaces nothing. *Update DirectX* changes the version of
      `bin\D3D12\D3D12Core.dll`.
- [x] Delete a mod's file that another program holds open: Windows says so, and the file is still listed.
- [ ] *Delete* on a mod's files: they are in the Recycle Bin and can be restored. Delete a whole mod while a file in
      `bin\plugins` is held: "Could not remove all files", and it works once the file is free. On a drive without a
      Recycle Bin, Windows asks. With `addons\<mod>\files` as a junction, only the junction goes.
- [ ] *Add Mod* with a real mod, a single file and a zip: version and product are the ones Explorer shows, the game
      loads it at the next start and *Mod Order* turns it off. *Delete Mod* then removes its `.ini` and its folder too.
- [ ] *Installed mods*: turn a mod off, start, and the game's log does not load it; on again, and it does. The rest of
      `mods\order.ini` is as before. Delete one: the question names what goes, and the row goes.
- [ ] Drag a mod from Explorer over the window and drop it, by hand: a sign says what the drop does, and the same dialog
      opens. A `.txt`, two files and a drop during a job do nothing and say why. The sign goes when the file leaves.
- [ ] Neural Rendering: get each package, start with each renderer, import a real model file. Hold `bin\OptiScaler.dll`
      open and press Play: the question names the program. Start once with it off: all placed files are
      gone. An older package is updated in the background (BITS) and installed at a later start.
- [ ] FSR 4.1.2 Lite, DittoSR and, on an RX 6000 or 7000, NoExcuse-SR and INT8 Exact: F1 names the one that was picked.
- [ ] FP8 Exact on an RX 9000 without `fp8-exact.sha256`: a short notice says that the pack is missing or not verified,
      and the game runs with regular FSR 4.
- [ ] *Get NoExcuse-SR* opens the page of its installer in the browser, and `bin\OptiScaler\custom` is there.
- [ ] Kerosene from *Jaxe managed* to *Latest upstream* and back: the menu opens with each, and *Restore* brings back
      ours.
- [ ] Shaders: compile, cancel, close the launcher during it; update, install local, roll back, repair; *Cache Storage*
      recycles into the Recycle Bin; move the cache to another drive and back, and cancel once.
- [ ] Write a shader archive and restore it into an empty cache. Start the game: nothing is prepared again.
- [ ] *Create Desktop Shortcut*; deleted by hand, it stays away. The first start leaves one alone that opens another
      install.

**Looks**

- [ ] The window's corners are round on Windows 11, also after maximizing and restoring. Windows 10 has square ones.
- [ ] The launcher opens in Glass, also when *Redline* or *Legacy* was picked in an earlier version. At 100 %, 150 % and
      200 % in WebView2, check blur on the sidebar, cards, Play bar, search box, lists, tips, messages and dialogs. The
      photo dims on scroll and in settings. Check small labels over the brightest areas. Switch to a custom background
      and back.
- [ ] Theme *Windows*: change the app mode of Windows between light and dark while the launcher is open.
      With light apps the panels are light and solid, without a photo, and every text can be read, also in dialogs.
- [ ] Move the pointer over Play, a long settings page and a dialog in Glass: the bright part of the edges follows a
      little behind, also at 150 % and 200 %, and goes out when the pointer leaves the window. Watch the CPU and GPU use
      while it moves on a slower PC with a large window; at rest there is none. With *Animation effects* off the edges
      stay still. While a dialog or the *Background* popup on Play is open, only its own edges light up, also when the
      pointer rests.
- [ ] The window buttons work up to the window's top right corner, with the sidebar on either side.
- [ ] *Background* on Play: pick a photo that has to be downloaded. A small copy shows at once, then the sharp one, and
      the colours follow. Start again: it is there from the first moment, also offline. Offline, another one says that
      it could not be downloaded and the one before stays.
- [ ] *Add a picture* and *Add from link* with a PNG, a JPEG, a WebP and the page of an Unsplash photo; remove them
      again.
- [ ] Check scrolling and idle CPU and GPU use on a slower PC, also with the game running. With *Transparency effects*
      off, check that the photo disappears and panels are solid. With *Animation effects* off, check that the title
      and buttons stay still. Check the borders in a contrast theme.

**Themes of your own**

- [ ] Import each file of `themes/`, export one, choose a picture in the editor, delete a theme and restore it from the
      Recycle Bin. Edit the file in another editor: the window follows.
- [x] Turn on a theme with `"css": "* { display: none !important }"` and wait 15 seconds: the look before is back. The
      three examples of `themes/` look as they should, also after a restart.
- [x] Ctrl+Shift+F8 during such a question, and a start with `-DefaultTheme`: the theme is off, its file is still there.
- [ ] Sidebar on the right and Play bar on top at 150 % UI scale. With a Windows contrast theme, picture and `css` are
      gone. With *Animation effects* off in Windows nothing moves.
- [ ] In the editor: Ctrl+Z inside a text box, the colour picker, closing the window with unsaved changes.
- [ ] Start the game with it: F1 and F10 have its accent and background.

**Keys and controller**

- [ ] Change, add, share, remove and reset keys on *Controls*, also with a German or French keyboard: the page shows
      what is printed on the key. Start the game: F10 > Controls has the same keys, and they act.
- [ ] Press the buttons at the side of a mouse and turn its wheel in the question for a key. Alt, F10 and Tab stay in
      the question; Esc closes it.
- [ ] Swap two buttons of a controller, change the vibration and the dead zone, and see all three in the game.
- [ ] Change a key in F10, close the game: the page shows it without a restart of the launcher.

**Coding assistants**

- [x] Add to Claude Code and to Codex, change the level, remove, in empty configurations. Claude Code connects, Codex
      lists it and starts it, and everything else in their files is as before. Also with an install in a folder with an
      umlaut, `&` and `%`.
- [ ] The same in a configuration that is used, while the assistant runs. Move the folder: the card offers *Update*.
- [ ] Ask the assistant for a setting, let it change one, and see it in the open window. With `Play`: let it start the
      game, then close the assistant; the game goes on.
- [x] `start /wait jaxe-launcher.exe -Mcp x` ends with exit code 2 and says why.

**Updates**, with a test release

- [x] End the launcher at each step of an update and start it again: the old version or the new one, never a mix.
- [ ] Update an install of v2027.01.02.2 with Check Updates, once from its `BUNT.exe` and once from its `BUNT
      Classic.cmd`, with the stock shortcut, one of your own to `jaxe Launcher.cmd` with a picture of its own, and one
      pinned to the task bar. Within a minute `jaxe.ps1` and the three `.cmd` files are gone, each shortcut opens
      `BUNT.exe`, and the picture is as it was. Settings, setups, theme, layout and window place are as before.
- [ ] The same where `BUNT.exe` was never opened before.
- [ ] *Switch Version* back to v2027.01.02.2: its `jaxe.ps1` and both launchers work. Then forward again.
- [ ] Switch to an older version and back. The launcher starts again each time, and `.jaxe-update` is gone after a
      moment.
- [ ] Hold `bin\jaxe.exe` open and update: the previous version comes back.

**Reports**, against a relay of your own (`JAXE_REPORT_URL`)

- [ ] *Save Logs* with an ordinary and a OneDrive desktop, and while the game runs.
- [ ] End the game in Task Manager, and let it crash: one question each, and `logs\launcher\crash-prompt.log` says why.
- [ ] With the relay of #659: log in, cancel it, refuse it in the browser, log out offline, log in with port 28461
      taken. Before that the launcher says that logging in is not switched on.

**When the window does not come**

- [ ] Without WebView2 (`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` set to an empty folder does the same): the box opens
      Microsoft's page, *Play without the window* starts the game, *Close* ends the program.
- [ ] The same after an update from v2027.01.02.2: that version is back, and Notepad says why.
- [ ] `BUNT.exe -PlainWindow`: the window comes, with its browser files in `%LOCALAPPDATA%\io.github.sak0a.bunt\plain`.
- [ ] Hold the page back (end `msedgewebview2.exe` right after the start): after 12 seconds the box comes, and each of
      its three buttons does what it says.
- [ ] Cut `BUNT.exe` short and run the Setup of the same version: it starts again.
- [ ] F10 > Restart the game, F10 > Save profile and F10 > Portable save, with the newest engine and with the RX 6000
      build: the game starts again without a question or a console.
