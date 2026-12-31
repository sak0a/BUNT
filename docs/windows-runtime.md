# Make a new Windows runtime

`tools/build_windows.py` takes everything BUNT does not build from one pinned archive, the runtime: DLLs, bundled mods, licenses and matching source. When a sync brings a launcher that expects other bundled files, the build stops before compiling and names them. Only the owner can make and upload a new runtime. No step here publishes a player release.

## What the runtime of 25 December lacks

The pinned `jaxe-v2026.12.25.1.zip` was made before the launcher that is now in this checkout.

| File in the package | Launcher expects | Runtime 2026.12.25.1 |
|---|---|---|
| `kerosene-patched/Kerosene.asi` | Rebuild of v0.15.0-alpha for Jaxe (F12) | **Lacks it.** That version came on 27 December (`abb3b060`). The release was made for v0.13.5-alpha. |
| `kerosene-patched/LICENSE`, `kerosene-patched/THIRD-PARTY.txt` | Both notices | **Probably lacks them.** Nothing asked for them before `abb3b060`. |
| `preinstalled/AddProne.zip` | SHA-256 `b56308fc8ab9300ffd8663325ff6b0b0f85e2dcfbc77b383ddfccf621586662c` | Probably has it. The launcher of that release has the same pin. |
| `kerosene-patched/kerosene.patch`, `bench-watch.ps1` | The versions of this checkout | Older. The builder takes both from `release/`, no new runtime needed. |

The table follows from the source history. The archive itself was not opened for it. This command gives the final answer for the real file, on Windows or Linux:

```powershell
python -B tools/build_windows.py --check-runtime target/package-cache/jaxe-v2026.12.25.1.zip
```

## Steps for the owner

Use the upstream release at or just below the synced commit. For the sync of `8175d28a` that is [v2026.12.29.1](https://github.com/JaxeMaster/Jaxe/releases/tag/v2026.12.29.1) (`b8cf5851`), two commits earlier. Its package check already demands both the current Kerosene and Prone Firing files.

1. Download the full Windows package and compare it with the digest GitHub lists. Stop if they differ.

   ```powershell
   $v = '2026.12.29.1'
   gh release download "v$v" --repo JaxeMaster/Jaxe --pattern "jaxe-v$v.zip" --dir target/new-runtime
   gh release view "v$v" --repo JaxeMaster/Jaxe --json assets --jq '.assets[] | {name, digest}'
   python -B tools/build_windows.py --check-runtime "target/new-runtime/jaxe-v$v.zip"
   ```

   The last command must print the same SHA-256. If it names a file, that package cannot be used.
2. List its entries and compare them with the old runtime. Review each new DLL, mod, license and source file. The builder leaves out `jaxe-launcher.exe` and `Jaxe-Classic-Launcher.cmd`.
3. In `tools/build_windows.py` set `BASE_VERSION` to the version and `BASE_SHA256` to the printed hash. Update the runtime name in `README.md` and take out its note that the package cannot be built. Update this file and `NEW_FOLDERS` in `tools/test_build_windows.py`.
4. Put the archive and the four files of `EXTRAS` in `target/package-cache/`. Then run the check and one full local build. The version has to be newer than the runtime.

   ```powershell
   python -B tools/test_build_windows.py
   python -B tools/bunt_release.py prepare 2026.12.30.1
   .\build.cmd --version 2026.12.30.1
   python -B tools/check_release_zip.py target/package/BUNT-v2026.12.30.1.zip --tag v2026.12.30.1
   ```

5. Upload only these five files as a **draft**, so that the release workflow can read them. Keep the old runtime until the new package has passed on Windows.

   ```powershell
   $files = @("jaxe-v$v.zip", 'sixm.dll', 'sixm_host.dll', 'fastermp-jaxe-source.patch', 'jaxe-rx6000-engine-3.zip') | ForEach-Object { "target/package-cache/$_" }
   gh release create "runtime-$v" @files --draft --repo sak0a/BUNT --title "Runtime $v" --notes "Build inputs"
   ```

**To keep the old runtime** and add only the menu, build `Kerosene.asi` as [release/kerosene-patched/README.md](../release/kerosene-patched/README.md) describes. Unpack the old runtime, add the menu with both notices and pack it again under a new version such as `2026.12.25.2`. Continue with step 3. The other bundled files then stay at 25 December, so check that the newer launcher works with them.

Never edit a pinned archive in place, take files from a player's install or lower a check to get a build through.
