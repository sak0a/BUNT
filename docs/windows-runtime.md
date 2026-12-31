# Make a new Windows runtime

`tools/build_windows.py` takes everything BUNT does not build from one pinned archive, the runtime: DLLs, bundled mods, licenses and matching source. When a sync brings a launcher that expects other bundled files, the build stops before compiling and names them. Only the owner can make and upload a new runtime. No step here publishes a player release.

## The runtime of 30 December

`jaxe-v2026.12.30.1.zip` is Jaxe's [release v2026.12.30.1](https://github.com/JaxeMaster/Jaxe/releases/tag/v2026.12.30.1), 103,501,150 bytes, SHA-256 `25c19b5a849bf4439d78abb90de2f21edc6f0738008ea15b977027fd7ab4b19b`. It replaces the runtime of 25 December, which lacked the current Kerosene menu.

Every program file in it that is new or has other bytes than on 25 December:

| File | Size | SHA-256 | Where it comes from | In BUNT's package |
|---|---:|---|---|---|
| `kerosene-patched/Kerosene.asi` | 8,908,288 | `a24e44c8204e9233e2acc8162ef668b85384d3eb2e7f187f8a3f833a027d841c` | Jaxe's rebuild of Kerosene v0.15.0-alpha with `kerosene.patch`. Both launchers expect this version. | Yes |
| `mods/quicksave.dll` | 43,520 | `c6c5ef2b7b8ccf1d1a943325f98ea2f0ccbd1573fb5fdf2c763beb9270817117` | Jaxe's build of SavageCore's Quicksave. Its source and patch are beside it in `licenses/quicksave` and fit `tools/quicksave`. | Yes |
| `optiscaler/OptiScaler.dll` | 30,337,024 | `7cb8b416d6dc4fab92845f2ff236f496e4eaa6852d37d9e305c5958f9f107c69` | OptiScaler nightly of 29 December (`17fca3b9`) | **No.** Nobody checked it here. The builder takes `release/optiscaler`, the nightly of 6 December. |
| `bin/jaxe.exe` | 26,476,032 | `3ae73af4bf17acf61ff1b1c12a69f2e920dfab06da468656fe7dc6a293188f0c` | Jaxe's engine | No, BUNT's own |

The other program files are the same as on 25 December. Compared with their makers' own packages, byte for byte: the DirectX 12 Agility SDK 1.621.0 (nuget.org), SDL 3.4.20, the three FSR libraries (AMD's FidelityFX SDK) and `steam_api64.dll` (the `steamworks-sys` crate 0.13.0, whose copy the build takes). Not compared: the Visual C++ runtime 14.50.35719, VISE's patched files and MFG Unlocker. The saves in `saves` and `bench/save` are the same as on 25 December too.

This checks an archive on Windows or Linux:

```powershell
python -B tools/build_windows.py --check-runtime target/package-cache/jaxe-v2026.12.30.1.zip
```

**Licence texts.** `release/licenses` has those that the runtime lacks, as their makers publish them: the Agility SDK from its nuget package, SDL from its release, the Visual C++ runtime from [Microsoft's licence page](https://visualstudio.microsoft.com/license-terms/vs2026-ga-visualcpp-v14-redist-runtime/) (the `.txt` has the words of the `.docx`), and mimalloc from its source. Take the new text with a new version of the file. Valve gives no licence text with `steam_api64.dll`.

## Steps for the owner

Use the upstream release at or just below the synced commit. The commands have the present one as an example.

1. Download the full Windows package and compare it with the digest GitHub lists. Stop if they differ.

   ```powershell
   $v = '2026.12.30.1'
   gh release download "v$v" --repo JaxeMaster/Jaxe --pattern "jaxe-v$v.zip" --dir target/new-runtime
   gh release view "v$v" --repo JaxeMaster/Jaxe --json assets --jq '.assets[] | {name, digest}'
   python -B tools/build_windows.py --check-runtime "target/new-runtime/jaxe-v$v.zip"
   ```

   The last command must print the same SHA-256. If it names a file, that package cannot be used.
2. List its entries and compare them with the old runtime. Review each new DLL, mod, license and source file. The builder leaves out `jaxe-launcher.exe` and `Jaxe-Classic-Launcher.cmd`, and it takes `optiscaler` from `release/`.
3. In `tools/build_windows.py` set `BASE_VERSION` to the version and `BASE_SHA256` to the printed hash. Update the runtime name in `README.md`, the tables of this file and `NEW_FOLDERS` in `tools/test_build_windows.py`.
4. Put the archive and the four files of `EXTRAS` in `target/package-cache/`. Then run the check and one full local build. The version has to be newer than the runtime.

   ```powershell
   python -B tools/test_build_windows.py
   python -B tools/bunt_release.py prepare 2026.12.31.1
   .\build.cmd --version 2026.12.31.1
   python -B tools/check_release_zip.py target/package/BUNT-v2026.12.31.1.zip --tag v2026.12.31.1
   ```

5. Upload only these five files as a **draft** and pre-release, so that the release workflow can read them and both updaters would pass over it if it were ever published by mistake. Keep the old runtime until the new package has passed on Windows.

   ```powershell
   $files = @("jaxe-v$v.zip", 'sixm.dll', 'sixm_host.dll', 'fastermp-jaxe-source.patch', 'jaxe-rx6000-engine-3.zip') | ForEach-Object { "target/package-cache/$_" }
   gh release create "runtime-$v" @files --draft --prerelease --repo sak0a/BUNT --title "Runtime $v" --notes "Build inputs"
   ```

**To keep the old runtime** and add only the menu, build `Kerosene.asi` as [release/kerosene-patched/README.md](../release/kerosene-patched/README.md) describes. Unpack the old runtime, add the menu with both notices and pack it again under a new version such as `2026.12.30.2`. Continue with step 3. The other bundled files then stay as they are, so check that the newer launcher works with them.

Never edit a pinned archive in place, take files from a player's install or lower a check to get a build through.
