# BUNT launcher

`BUNT.exe`: a Rust backend and a TypeScript window in Microsoft Edge WebView2. Until January 2027 BUNT also had the
PowerShell launcher it was ported from. What was compared with that one is in `tests/known` now, and
[DECISIONS.md](DECISIONS.md) says what was decided on the way, with the [open Windows checks](DECISIONS.md#checks-on-windows).

Run `.\build.cmd` from the repository root to build both programs and package them as the
[installer and portable ZIP](../README.md#bunt-windows-build). The commands below are for development.

## Run it

You need [Rust](https://rustup.rs), Node.js 24 or newer and pnpm. In this folder:

```sh
pnpm install
pnpm tauri dev                 # the app, reloading as you edit
pnpm tauri build --no-bundle   # src-tauri/target/release/BUNT.exe
pnpm dev                       # the window alone, in a browser at http://127.0.0.1:1420
```

The app works on the install it stands in, or on one in a folder above it, and in a checkout on `release/` of this
repository. Set `JAXE_LAUNCHER_ROOT` to use another one. Without a `jaxe.ini` there, the first start makes one with
settings picked for the PC.

It takes [parameters](DECISIONS.md#command-line-and-environment) such as `-NoGui`, `-Tune 60` or `-NoGui -PreviewLaunch`. A program with a window
does not keep a command prompt waiting, so a script that needs its end or its exit code (0 done or cancelled, 1 failed)
starts it like this:

```bat
start "" /wait BUNT.exe -NoGui
echo %ERRORLEVEL%
```

```powershell
$p = Start-Process .\BUNT.exe -ArgumentList '-NoGui' -PassThru; $null = $p.Handle; $p.WaitForExit(); $p.ExitCode
```

`Start-Process -Wait` would also wait for the game that `-NoGui` starts. What it prints goes into a file with
`start "" /b /wait BUNT.exe -NoGui -PreviewLaunch > plan.txt` in a command prompt, and with
`.\BUNT.exe -NoGui -PreviewLaunch | Set-Content plan.txt` in PowerShell, where `>` writes nothing.

**Coding assistants.** With `-Mcp Read`, `Settings` or `Play` the program is an MCP server on standard input and output, for
Claude Code, Codex and others. Players add it on the System page. [MCP.md](MCP.md) says what an assistant can do and see.

**Preview.** In a browser, and on macOS, the window uses sample game data and is labelled *Preview*. Play layout preferences are local. The Mac preview can exchange layout drafts with a local assistant. On
macOS, setting `JAXE_LAUNCHER_ROOT` turns the backend on, to work on a copy of an install. In a browser's console,
`jaxePreview` plays the other programs: `jaxePreview.outside({ VSync: "On" })`, `jaxePreview.state("missing")`,
`jaxePreview.failSaves("busy")`, or `failSaves("refused", "Extra")` for saves of one setting only.
`pnpm build && pnpm vite preview` serves the built page under the content security policy it has in the app.

## Customize Play

[Standard layout](../docs/bunt-play-standard.png) · [Widget Lab](../docs/bunt-play.png) · [Previous Play screen](../docs/bunt-play-before.png)

Open **Play → Edit layout** to try Minimal, Standard, Performance, Modder, Tester or Widget Lab. Drag sections or use the arrows,
choose widths and detail levels, and preview which sections appear before, during and after play or on a warning.
The right rail has Add, three movement modes, earlier/later arrows and component settings. Hover or focus an icon
to see its name. Select a card and open component settings to adjust visibility, detail and fields.

Drag the selected card’s lower right handle to resize it. The arrow keys on that handle also resize it. Magnetic
widths snap to a 12-column grid. Hold Option or Alt for fine control. The layout stores a relative width and
a minimum height, so text can wrap when the window narrows. **Reset size** restores the original size.

**Widget Lab** includes a run snapshot, a Night Traffic switch, a last-session graph and benchmarks. Use **+**
to add up to eight custom cards to any layout. Name each card in its settings and pick the fields or mod.
The active save profile and the latest release seen by the VISE updater are separate from save slots and
the installed VISE version. Opening Play never starts a version check. Peak FPS uses the highest five-second
reading. The graph groups long sessions into at most 96 averages. The Mac preview shows sample data.

A mod switch displays its target filename and changes the same setting as Mods when you operate it on Play.
It is disabled during editing and gameplay, or if the target is missing, ambiguous or unavailable.
The Mac sample starts with Night Traffic off. Its switches affect only the current preview session.

**Movement** starts in Magnetic mode. Drag a section to align it to the grid, a neighboring edge or the center.
Hold Option on Mac or Alt on Windows for free placement, or select Free. Arrow keys move a focused handle.
Choose **Reset position** for one section or **Auto rows** to put every section back in order. Positions adapt
to the available width. A full-width section moves vertically. Narrow it to move it horizontally.

**[Layout assistant](MCP.md#play-layouts)** can draft new layouts or propose changes to saved ones.
Review the suggestion on Play. Save to apply, cancel to return to the original, or dismiss to clear the draft.

**Save as** gives the layout a name and saves a new copy. **Save layout** updates the selected named layout
or uses the original Custom slot when editing a built-in preset. Use the Layout menu on Play to switch instantly.
Preview and live installations keep separate preferences.

**Customization** brings the Play layouts together with themes, language, UI scale and help-bar visibility.
Select a layout to edit, copy or export it. You can rename or remove your own copies. **Export layout** writes
one JSON file with its name, section order, sizes, detail levels, visibility rules, selected field names,
card titles and linked mod basenames. Custom cards and resized layouts use version 2. Simpler layouts retain
the original version 1 format. Switch states stay local.
Game settings, file paths, themes, account information and session values stay out of it. **Import layout**
accepts a BUNT Play layout up to 16 KB and asks for a unique name before adding it. A duplicate gets a suggested
suffix. Cancelling leaves the selected layout and library unchanged. The importer also accepts earlier <code>jaxe-play-layout</code> files. BUNT exports use <code>bunt-play-layout</code>.

The game's folder and this PC stand above the settings of **System**. If the game folder is missing, Play shows the
folder picker regardless of the layout.

## Where a setting stands

`schema/settings.json` says which settings there are, with their defaults and choices; `schema/window.json` says where the
window has them: **Graphics** in five parts, with the rows that `settings.json` has under *Detail* and *Frame generation*.
The window and the MCP tools read both. A new row that `window.json` does not name shows at the end of its page, and
`pnpm test` names it.

## The quality levels

One table, `quality` in `schema/settings.json`: what each level picks for each row, what the Xbox Series X has, and what
the row costs where somebody measured it.

- A row goes to another value, or gets its costs: change its line.
- Ultra stays at High's value on a row whose last step makes the picture no better: `held`, and a `quality.held.*` text
  that tells the player why. The bar and the dots count such a row as full.
- The game turns out never to read a row: take the row out of its page and out of `quality`, and put its key into `unread`,
  so that saved values stay. Then take it out of the tests that name it.

`tests/quality.test.mjs` fails when a row goes down from one level to the next, or when High is below the console or below
what an RX 9070 XT gets on *Auto*. *Auto* itself is in `src-tauri/src/launch/profile.rs`, by the card.

## Test it

```sh
pnpm build                                  # type check and build
pnpm test                                   # the window: schema, search, texts, rows, saving
cd src-tauri && cargo test                  # the backend
cargo clippy --all-targets -- -D warnings   # also with --target x86_64-pc-windows-msvc
```

**Known results.** Many tests compare what they find with a file in `tests/known` or `src-tauri/tests/known`: the plan of
every choice on every kind of PC, what is read from old settings files, what an import, an update or a restored save
leaves. All of it was the same in the PowerShell launcher when those files were written. A change that is meant to change
them is written there with

```sh
BUNT_WRITE_KNOWN=1 pnpm test
cd src-tauri && BUNT_WRITE_KNOWN=1 cargo test
```

Read the difference in Git line by line before you commit it: that is the review. `plans-*.txt` has a case in each
paragraph, the numbers of its PCs (`plans-pcs.txt`) and what it changes beside the same PC with the settings as they come.
No test uses the network. Do not write these files as root, for whom no file is unreadable.

## A new setting, text or add-on

These files are written by hand. `pnpm sync` puts them in order, so that one changed value is one changed line, and
writes `schema/controls.json` (the game's actions, their standard keys and the controller's buttons) from the engine's
`gameinput/mnk.rs` and `padcfg.rs`.

- `schema/settings.json`: defaults, pages, rows, choices, themes, tools, fixes, key bindings, switches. A new key needs
  its default, a row on a page, a place in `schema/window.json`, its
  texts (`lbl.<key>`, `help.<key>`) and, in `src-tauri/src/launch/plan.rs`, what it does.
- `schema/addons.json`: versions, addresses and hashes of the add-ons. Nothing is downloaded without one of them.
- `src/locales/en.json` and `src/strings/*.json`: the English texts, which every language falls back to. New ones go into
  the file of their area in `src/strings/`.
- `src/locales/<language>.json` and `src/translations/de.json`: the translations.

**An English text is new or says something else?** You do not have to translate it. Put its key into `de` of
`src/translations/open.json`, in order, and delete the German it had, so that the launcher shows the English. A text that
Turkish has goes into `tr` the same way. `pnpm test` prints the list and fails for a key that is neither translated nor
listed, that is both, or that English does not have. It cannot see a changed text that nobody listed.

**What Jaxe changes in its `jaxe.ps1`** no longer comes along by itself. When Jaxe is merged, read the difference of that
file since the last merge, and bring what BUNT wants into the files above and into `src-tauri/src`. Names such as
`Start-Game` in comments are the functions of `jaxe.ps1` ("the PowerShell launcher") whose work that code does, so that
you find the place.

## After a change to the look

Colours, sizes, distances and times are variables in `src/styles/theme.css`, so that a theme reaches all of them. What a
theme can set is in `schema/theme.json`, by hand, with its texts in `src/strings/themes.json`. After a change to either,
`node tools/themes.mjs` writes `schema/theme.schema.json` and the tables of [THEMES.md](THEMES.md).

The launcher has one look, Glass. It sets the values of `schema/looks.json` over `theme.css`, and `src/styles/glass.css` has
the rest. A light theme (*Windows* with light apps, or a player's with dark text) gets `data-light`: solid panes and no
photograph. Earlier versions kept a picked look in `themes\.look` of the player's folder; the file is left alone and not read.

## Backgrounds

Glass shows a photograph and takes its colours and the strength of its panes from it. `schema/backgrounds.json` lists
the photographs: who took them, their page, the address they are downloaded from when a player picks one, and their
`tones`. All are from Unsplash under the [Unsplash License](https://unsplash.com/license). The first one, *Ocean Drive* by
Sunira Moses, is the default and comes with the launcher as `src/assets/ocean-drive.webp`, so it works offline. The others
have only a small copy in `src/assets/backgrounds/`. Only add pictures whose licence allows this: no game artwork.

`src/theme/palette.ts` makes the colours from the `tones` and works out how much of a picture may show before text gets
hard to read. `pnpm test` checks that for every photograph and every setting. The downloads, the pictures of the player's
own and the choice are in `%LOCALAPPDATA%\BUNT\backgrounds`.

## Where things are

| Folder | What |
|---|---|
| `schema/` | One description of all settings, read by the window, the search and the backend; the add-ons; `controls.json`, the game's keys and buttons; `theme.json`, everything a theme can set; `looks.json`, what Glass sets; `backgrounds.json`, the photographs of Glass |
| `src/areas/`, `src-tauri/src/<area>/` | What the launcher does, by area: `hardware`, `launch`, `start`, `play`, `fixes`, `addons`, `neural`, `saves`, `shaders`, `transfer`, `controls`, `tune`, `updates`, `reports`, `themes`, `backdrops`, `mcp`. The same name on both sides |
| `src/shell/` | Sidebar, title bar, help panel, launch dock, questions, keyboard |
| `src/pages/`, `src/controls/` | Pages and setting rows, and what they are made of |
| `src/state/` | Schema, values, rules of the rows, saving, search, languages; no DOM, so Node tests them as they are |
| `src/strings/`, `src/locales/`, `src/translations/` | Texts |
| `src/theme/`, `src/styles/` | Themes, UI scale, styles. `theme.css` has every value a theme can change, `palette.ts` the colours of a photograph, `backdrop.ts` what shows it, `light.ts` the light on the edges of Glass, `layout.css` its layouts, `background.css` the picture of a theme, `glass.css` the look Glass, `small.css` the small windows, `contrast.css` Windows contrast themes |
| `themes/` | Example themes. [THEMES.md](THEMES.md) says how to make one |
| `src/bridge/` | The way to the backend, and the preview's stand-in for it |
| `src-tauri/src/` | `ini` the file format, `settings` its rules, `store` the file on disk, `backend` and `actions` what the window can ask for, `job` and `ui` long work and its questions, `files`, `net`, `process` the outside world |
| `tests/known/`, `src-tauri/tests/known/` | What the tests found when everything was right |
| `tools/` | `sync.mjs`, `themes.mjs`, and what the tests of the MCP tools ask the window |

How the two sides talk:

- **Facts** go to the window: what the backend found out (the PC, the game, the add-ons), by name. Each area's
  `refresh` works them out again after a change of settings and after each job.
- **Actions** go to the backend: `app.run("<area>.<name>", input)`. Quick ones answer at once.
- **Jobs** are for long work and for everything that asks the player. One runs at a time. A job reports steps, asks
  questions and can be cancelled; the dock and the dialogs show it. Without a window (`-NoGui`) the same code asks in
  message boxes or takes the careful answer.

## Rules

- Files, processes and the network belong to Rust. The window sends names from fixed lists, choices, numbers and typed
  text, never a path, an address or a command line, and the backend checks them again. Lists of files to choose from stay
  in Rust; the window gets labels and an id. Advanced switches that name files are the one exception, and Rust asks
  about them in a dialog of Windows before it saves them.
- Private keys (`TesterKey` and others) never reach the window, a log or an error text. `src-tauri/src/schema.rs` decides
  which settings do, `reports/private.rs` what a report may hold.
- A save changes only the lines of the settings that changed; when a value from an older version would hide the change,
  outdated values are brought up to date with it. Unknown keys, comments and what another program changed meanwhile stay.
  The file is replaced in one step, with a byte-order mark and CRLF.
- What is downloaded is checked against a pinned SHA-256 or the release's own list before it is used.
- Files of the player are replaced as a whole or not at all, and a link is never followed when something is deleted.
- Nothing pretends: a control that has no effect is absent or says so.
- Read [DECISIONS.md](DECISIONS.md) before changing how something behaves.

## Licence

GPL-3.0-or-later, like the rest of jaxe. The structure, the build setup, the save queue in `src/state/settings.ts` and
the text matching and the way of ranking in `src/state/search.ts` come from the launcher of
[vicity](https://github.com/saka-at/vicity) (GPL-3.0-or-later). Backend files that take parts from there name them at
their top. The icons are Microsoft's Fluent UI
System Icons under the MIT licence, see `src/icons/LICENSE.txt`; those of the window buttons are our own. Fluxer's logo is by Fluxer Platform AB under CC BY-SA
4.0, see `src/icons/FLUXER.txt`. Segoe UI and Cascadia Mono come with Windows and are not shipped.
