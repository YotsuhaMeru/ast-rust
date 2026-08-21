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

For development, if a selected game has no `root.pfs`, the runtime falls back to `dev/unpacked_assets_<game>`. The corresponding `gamepfs/<game>` directory must still exist because its name identifies the game and it remains the root for movies, settings, and save data.

To bypass game selection and explicitly specify a PFS archive:

```powershell
.\target\release\artemis-ast-runtime.exe ".\gamepfs\hamidashi\root.pfs"
```

To specify a scenario directly as well:

```powershell
.\target\release\artemis-ast-runtime.exe ".\gamepfs\hamidashi\root.pfs" "**-01.ast"
```

Numbered patch files such as `root.pfs.000` are automatically detected from the same directory as the base `root.pfs`. They are overlaid in ascending numeric order. If the same logical path exists in multiple archives, the file from the patch with the highest number takes precedence. If a patch archive itself is specified as the first argument, the corresponding base PFS and all patches are automatically loaded as well.

An unpacked asset root can also be specified:

```powershell
.\target\release\artemis-ast-runtime.exe "C:\path\to\unpacked_game" "**-01.ast"
```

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

## Compatibility Limitations

This is not a complete reproduction of the original A**\*\*** engine. It is a clean native reimplementation intended to view and progress through the unpacked main game content.

- Lua expressions used by `eval` and `cond` are not evaluated at this time. For complex flag-based branches, select the desired AST directly from the launcher.
- `fgact`, advanced transitions, masks, screen shake, camera movement, and similar effects are simplified or safely ignored.
- Advanced loop information and delta composition for `.sli` files are not fully reproduced.
- Video playback requires `ffmpeg.exe`. `ffplay.exe` is also required when audio playback is needed. Place these executables in the same directory as the runtime or somewhere on `PATH`. Video is displayed inside the game window; no auxiliary player window is shown.
- Backlog, configuration, gallery, and the original title UI are not reproduced.
- When the display text for a `select` command cannot be recovered, the destination filename or label name is displayed instead.
- Route-unlock conditions and achievement processing that exist only in the original system Lua scripts are not executed.

Unknown presentation commands are ignored so that they do not interrupt scenario progression.

## Tests

```powershell
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

The test suite includes parser unit tests, dialogue conversion tests, a corpus test that parses every AST under `assets/script`, and the following PFS tests:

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
