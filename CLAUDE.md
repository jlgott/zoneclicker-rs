# zoneclicker-rs — rules for every agent

A straight Rust port of the Python app at the sibling repo `zoneclicker` (github.com/jlgott/zoneclicker) (the **reference**). Mouse-free clicking for Windows: Right Alt opens a translucent grid of home-row boxes, two letters pick a box, a mini keyboard appears in it, a letter highlights a key, Space clicks, Enter double-clicks. The goal is one tiny `zoneclicker.exe` that just works: no Python, no install.

Behaviour must match the Python reference exactly. When unsure what it should do, read the reference (`zoneclicker/core.py`, `edges.py`, `settings.py`, `log.py`, `replay.py`, and its `CLAUDE.md` "Behaviour (v1)"). Do not invent behaviour.

## The one architecture rule: state + action -> new state

```
update(state, action) -> (new_state, effects)
```

- `State`, `Action`, `Effect` are Rust enums of plain data (`#[derive(Clone, Debug, PartialEq, Eq)]`). Same variants and fields as the Python dataclasses.
- `update` is PURE: no IO, no clocks, no globals. Use `match`. Geometry is pure functions in whole-desktop pixels.
- All IO lives in the edges file (`src/edges_windows.rs`). Edges turn Windows events into `Action`s on one queue and carry out `Effect`s.
- `main.rs` only wires.
- Every action is appended to the log before `update` (when `log = true`); `replay` runs a log through `update` without effects and only prints. Replay never touches `edges`.

## Write it simple

- Readable beats clever. Short files, one job each. Typed out in full.
- No traits of our own, no generics of our own, no macros of our own, no `unsafe` outside the edges files, no `unwrap()` on user input (settings, log files): give a clear message instead.
- `cargo fmt` and `cargo clippy -- -D warnings` must be clean.

## Layout (fixed)

- `src/core.rs` — `Rect`, `State`, `Action`, `Effect`, geometry, `update`. Pure.
- `src/settings.rs` — built-in defaults; reads `settings.toml` next to the exe if it exists.
- `src/log.rs` — action <-> JSON line, append to `log/YYYY-MM-DD.jsonl` next to the exe (UTC date).
- `src/replay.rs` — `zoneclicker.exe replay <file>` prints each step.
- `src/lib.rs` — `pub mod core; pub mod settings; pub mod log; pub mod replay;` (pure, builds and tests on Linux).
- `src/edges_windows.rs` — Windows only (keyboard hook, overlay windows, drawing, mouse). Declared in `main.rs`, `#[cfg(windows)]`.
- Each platform gets its own `src/edges_<os>.rs` with the same public functions (same names and signatures as edges_windows.rs); main.rs picks one with `#[cfg]` and `use edges_<os> as edges;`. No trait.
- `src/main.rs` — wiring and the message loop only.
- `Dockerfile`, `build.ps1` — the only way to build (see below).
- `settings.toml` — example settings with the defaults, same keys as the Python reference.

## Dependencies (fixed; ask before adding any)

- `windows-sys` (Windows only: `[target.'cfg(windows)'.dependencies]`)
- `serde` (derive), `toml`, `serde_json`
- No `chrono`/`time`: the UTC date and ISO time come from `SystemTime` with a small days-to-date function in `log.rs`.

## Build: Docker only

Nothing is installed on Windows. `rust:latest` is the base image. All downloads (mingw, the Windows target, crates) happen inside the container.

- `Dockerfile`: `FROM rust:latest`, install `mingw-w64`, `rustup target add x86_64-pc-windows-gnu`, add `rustfmt` and `clippy`, copy `Cargo.toml` + `Cargo.lock` first and fetch, then copy the source, then run `cargo fmt --check`, `cargo clippy --target x86_64-pc-windows-gnu --release -- -D warnings`, `cargo test --lib`, `cargo build --release --target x86_64-pc-windows-gnu`.
- `build.ps1`: `docker build -t zoneclicker-rs .`, then a run with **only** the empty `out/` folder mounted that copies the exe to `out/zoneclicker.exe`. `out/` and `target/` are gitignored.
- Release profile: `opt-level = "z"`, `lto = true`, `strip = true`, `panic = "abort"`, `codegen-units = 1`.
- Console app (not `windows_subsystem = "windows"`): closing the console window quits it.

## Testing rules for agents

- Agents NEVER run `zoneclicker.exe`, send keystrokes, move the mouse, or open windows. Windows blocks focus stealing and tests have typed into the user's apps before. Only the user runs the app.
- Checks are: the Docker build passing (fmt, clippy, tests, release build) and the exe existing in `out/`.

## Other rules

- Fully offline at run time. No network, no telemetry.
- One change per commit. Commits use the neutral identity `zoneclicker-dev <zoneclicker-dev@localhost>`, `TZ=UTC`, and no `Claude-Session` line. No personal info anywhere: this repo will be public. MIT licence, "zoneclicker contributors".
- v1 is the main monitor only, but every coordinate is whole-desktop pixels and the process is per-monitor DPI aware, so multi-monitor means more grids, not a rewrite.
