# zoneclicker

Mouse-free clicking for Windows, like Vim for the desktop. Press Right Alt and a translucent grid covers the screen. Type two letters to pick a box, a mini keyboard appears inside it, type a letter to pick a spot, then press Space to click. One small `zoneclicker.exe`: no install, no network.

This is the Rust port. The Python version at github.com/jlgott/zoneclicker is the reference; behaviour matches it.

## Platforms

Windows 10/11 only for now. Other platforms are planned.

## Use

Download `zoneclicker.exe` and double-click it. A console window opens; close it to quit.

- **Right Alt**: open or close the overlay.
- **Two letters** (home row `a s d f g h j k l`): pick a box. The first letter is the row, the second the column.
- **A letter**: highlight a key on the mini keyboard. Another letter moves the highlight.
- **Arrows**: nudge the mini keyboard a few pixels.
- **Space**: click. **Enter**: double-click.
- **Esc**: back one step; closes at the top.
- **? or /**: help.

While the overlay is open every key is swallowed, so nothing reaches other apps.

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
