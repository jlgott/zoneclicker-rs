# zoneclicker-rs

Mouse-free clicking for Windows, like Vim for the desktop. Press Right Alt and a translucent grid covers the screen. Type two letters to pick a box, a mini keyboard appears inside it, type a letter to pick a spot, then press Space to click. One small `zoneclicker.exe`: no install, no network.

This is the Rust port. The Python version (zoneclicker) is the reference; behaviour matches it.

## Platforms

Windows 10/11 only for now. Other platforms are planned.

## Use

Download `zoneclicker.exe` from the [latest release](../../releases/latest) (under **Assets**) and double-click it. A console window opens; close it to quit.

- **Right Alt**: open or close the overlay.
- **Two letters** (home row `a s d f g h j k l`): pick a box. The first letter is the row, the second the column.
- **A letter**: highlight a key on the mini keyboard. Another letter moves the highlight.
- **Arrows**: nudge the mini keyboard a few pixels.
- **Space**: click. **Enter**: double-click.
- **Esc**: back one step; closes at the top.
- **? or /**: help.

While the overlay is open every key is swallowed, so nothing reaches other apps.

## Is it safe?

zoneclicker uses the same Windows features a keylogger would, so here is exactly what it does with them.

- **A global keyboard hook.** While zoneclicker runs, it installs a low-level keyboard hook (`SetWindowsHookExW` with `WH_KEYBOARD_LL`). Windows then passes it every key press on the system, in every app. This is the only way to catch Right Alt wherever you are.
- **While the overlay is closed**, it only checks for Right Alt. Every other key goes straight on to your apps. It keeps no record of them, only which keys are held down right now, so each release goes to the same place as its press.
- **While the overlay is open**, it swallows every key so nothing you type for the grid reaches another app. Keys sent by other programs still pass through.
- **Mouse.** It moves the cursor (`SetCursorPos`) and sends clicks (`SendInput`) only when you press Space or Enter.
- **No network.** The program has no network code at all.
- **No log by default.** With `log = true` it writes the overlay's actions (Right Alt, the box and key letters you typed inside the overlay, clicks) to `log/` next to the exe. Keys typed in your normal apps are never logged. The log never leaves your machine.
- **Closing the console window quits it.** Windows removes the hook when the process ends, even after a crash, so your keyboard can't stay captured.

The exe is not code-signed, so Windows SmartScreen or an antivirus may warn about it: an unknown program with a keyboard hook looks like a keylogger to them. All the code is in `src/` (the hook is in `src/edges_windows.rs`). If you'd rather not trust the download, build it yourself with Docker (see Build below) and check it against the SHA-256 on the release page.

## Settings (optional)

Put a `settings.toml` next to `zoneclicker.exe` to change the hotkey, colours, opacity, or to keep an action log. See the example `settings.toml` in this repo. Every key is optional.

With `log = true`, actions are written to `log/YYYY-MM-DD.jsonl` next to the exe. Replay one with `zoneclicker.exe replay <file>`.

## Build

Needs only Docker. Nothing else is installed on your machine.

```
powershell -File build.ps1
```

This formats-checks, lints, tests and builds inside a container, and leaves `out/zoneclicker.exe`.

## Licence

MIT. See `LICENSE`.
