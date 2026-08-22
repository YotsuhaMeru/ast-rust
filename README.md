# A**\*\*** AST Native Rust Runtime

A standalone Rust runtime that directly loads A**\*\*** `.pfs` archives or unpacked game data.

## Requirements

- Windows 10/11
- Rust 1.85 or later (Edition 2024)
- One or more games arranged as `gamepfs/<game>/root.pfs`

## Build and Run

```powershell
cargo build --release
.\target\release\artemis-ast-runtime.exe
```

When no arguments are provided, the runtime discovers each `gamepfs/<game>` directory and displays its directory name in a game selection screen. After a game is selected, `gamepfs/<game>/root.pfs` and its numbered patches are loaded. Loose movies are resolved from `gamepfs/<game>/movie`.

For development, if a selected game has no `root.pfs`, the runtime falls back to `dev/unpacked_assets_<game>`. For example, `gamepfs/h********` uses `dev/unpacked_assets_h********`, while `gamepfs/r********` uses `dev/unpacked_assets_r********`. The corresponding `gamepfs/<game>` directory must still exist because its name identifies the game and remains the root for movies, settings, and save data.

Game-specific layout is read from `system/table/list_windows.tbl` instead of being selected by hardcoded Rust paths. This includes script names and extensions, script/image/sound/movie roots, logical image and sound aliases, language-specific UI directories, and system-voice groups. r**\*\*\*\***'s `system.ui_path` and `lang.ja` values are composed to locate Japanese UI assets.

To bypass game selection and explicitly specify a PFS archive:

```powershell
.\target\release\artemis-ast-runtime.exe ".\gamepfs\h********\root.pfs"
```

To specify a scenario directly as well:

```powershell
.\target\release\artemis-ast-runtime.exe ".\gamepfs\h********\root.pfs" "**-01.ast"
```

Numbered patch files such as `root.pfs.000` are automatically detected from the same directory as the base `root.pfs`. They are overlaid in ascending numeric order. If the same logical path exists in multiple archives, the file from the patch with the highest number takes precedence. If a patch archive itself is specified as the first argument, the corresponding base PFS and all patches are automatically loaded as well.

An unpacked asset root can also be specified:

```powershell
.\target\release\artemis-ast-runtime.exe "C:\path\to\unpacked_game" "**-01.ast"
```

## Headless AST Diagnostic Mode

To read every AST without initializing the renderer or opening a game window, run the dedicated diagnostic binary:

```powershell
cargo run --release --bin artemis-ast-diagnostic -- ".\dev\unpacked_assets_<game>"
```

A PFS archive can be scanned in the same way. If the source is omitted, every game discovered under `gamepfs` is scanned:

```powershell
cargo run --release --bin artemis-ast-diagnostic
```

The scanner includes all top-level AST files, including brand, `scene_*`, and `pack` scripts hidden by the normal launcher. It continues after individual read or parse failures and logs:

- AST read, UTF-8, parse, and structural errors
- Commands unsupported by the Rust runtime
- Missing script and label targets
- Launcher-hidden AST inclusion
- Positional dialogue-language lookup
- Direct or destination-based choice-caption fallbacks
- Unconditional branch fallbacks
- Compatibility no-ops used in place of native Lua/UI behavior

Output is written to the console and to `ast-read-diagnostic.log`. Use `--log` to select another file:

```powershell
cargo run --release --bin artemis-ast-diagnostic -- ".\gamepfs\<game>\root.pfs" --log ".\diagnostics\<game>.log"
```

The command exits with code `1` after completing the scan if one or more AST errors were found, and code `2` if diagnostic initialization itself failed. Warnings and fallbacks do not produce a failing exit code.

## Controls

### Game Select and Launcher

| Action         | Key                               |
| -------------- | --------------------------------- |
| Move selection | `↑` / `↓` / `PageUp` / `PageDown` |
| Confirm        | `Enter` / `Space` / Left Click    |
| Exit           | `Escape`                          |

### Scenarios

| Action                  | Key                                                                   |
| ----------------------- | --------------------------------------------------------------------- |
| Advance dialogue        | `Enter` / `Space` / Left Click                                        |
| Toggle auto mode        | `A`                                                                   |
| Toggle skip mode        | `S`                                                                   |
| Toggle message display  | `H`                                                                   |
| Quick save              | `F5`                                                                  |
| Quick load              | `F9`                                                                  |
| Stop scenario           | `Escape`                                                              |
| Skip video / staff roll | `Escape` (the staff roll can also be skipped with the confirm action) |

Quick saves are stored as `gamepfs/<game>/rust_savedata.json` for games launched from the selector. Explicitly supplied PFS archives or unpacked directories continue to store saves beside/in the supplied source. Saves are completely independent of the original engine's save data and are not converted between formats.

## r**\*\*\*\*** Compatibility

r**\*\*\*\*** startup scenarios use the same AST runner and include support for the game's `brandlogo`, one-shot `keyskip`, external-link `addbtn`, `タイトル`, `vo2`, and `skipstop` commands. Brand-logo playback follows the native mode distinction: normal movies prefer the extension configured by the game table, while mode 2 prefers `.ogv`. Optional brand system voices are selected from the table's `csv.sysse` group and continue playing when the logo movie starts.

Logical paths such as `:bg/`, `:fg/`, `:vo/`, `:se/`, and `:sysse/` are resolved through aliases loaded from the selected game's table. Preloading uses the same configuration and collects every candidate from randomized system-voice groups.

## Compatibility Limitations

This is not a complete reproduction of the original A**\*\*** engine. It is a clean native reimplementation intended to view and progress through the unpacked main game content.

- The runtime evaluates numeric assignment and comparison expressions involving `f.*`, `g.*`, and read-only system-state `s.*` values. Arbitrary Lua expressions and system Lua functions are not executed. For branches requiring unsupported Lua behavior, select the desired AST directly from the launcher.
- Some advanced presentation behavior, masks, camera movement, and game-specific UI effects are simplified or safely ignored.
- Advanced loop information and delta composition for `.sli` files are not fully reproduced.
- Video playback requires `ffmpeg.exe`. `ffplay.exe` is also required when audio playback is needed. Place these executables in the same directory as the runtime or somewhere on `PATH`. Video is displayed inside the game window; no auxiliary player window is shown.
- Backlog, configuration, gallery, and the original title UI are not reproduced.
- When the display text for a `select` command cannot be recovered, the destination filename or label name is displayed instead.
- Route-unlock conditions and achievement processing that exist only in the original system Lua scripts are not executed.

Unknown presentation commands are ignored so that they do not interrupt scenario progression.

## Tests

Use the complete project quality gate:

```powershell
cargo fmt --all -- --check && cargo test && cargo clippy --all-targets --all-features -- -D warnings && cargo build --release
```

The test suite includes parser and table-configuration unit tests, dialogue conversion tests, optional development-corpus tests for both h**\*\*\*\*** and r**\*\*\*\***, runtime behavior and preload tests, and the following PFS tests:

- PF2/PF6/PF8 header detection and rejection of abnormal sizes
- PF8 SHA-1 XOR and encryption phase handling across 1 MiB chunk boundaries
- PF8 creation/readback/extraction round trips
- Entry lookup with normalized case and Windows/Unix path separators
- Rejection of absolute paths, `..`, drive prefixes, and other unsafe paths during extraction
- Real-archive compatibility verification when `root.pfs` is present in the repository
- Numeric-order overlay of numbered patches

## Credits

- [pfs_upk](https://github.com/nextgal/pfs_upk)
- [pfs_rs](https://github.com/sakarie9/pfs-rs)
