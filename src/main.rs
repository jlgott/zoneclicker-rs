//! Wiring and the message loop only.

// Future platforms: add `#[cfg(target_os = "linux")] mod edges_linux;` and `use edges_linux as edges;`,
// and the same for macos.
#[cfg(windows)]
mod edges_windows;
#[cfg(windows)]
use edges_windows as edges;

#[cfg(windows)]
use std::path::{Path, PathBuf};

#[cfg(windows)]
use zoneclicker::core::{update, Action, State};
#[cfg(windows)]
use zoneclicker::log::append_action;
#[cfg(windows)]
use zoneclicker::replay::replay;
#[cfg(windows)]
use zoneclicker::settings::load_settings;

#[cfg(not(windows))]
fn main() {
    println!("zoneclicker runs on Windows only");
}

/// Print the problem, wait for Enter so the console stays readable, then quit.
#[cfg(windows)]
fn fail(message: &str) -> ! {
    println!("{message}");
    println!("Press Enter to close.");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    std::process::exit(1);
}

/// A start-up problem: say what could not start.
#[cfg(windows)]
fn cannot_start(message: &str) -> ! {
    fail(&format!("zoneclicker: cannot start: {message}"))
}

/// The folder zoneclicker.exe is in: settings.toml and log/ live there.
#[cfg(windows)]
fn exe_folder() -> PathBuf {
    match std::env::current_exe() {
        Ok(path) => match path.parent() {
            Some(folder) => folder.to_path_buf(),
            None => PathBuf::from("."),
        },
        Err(_) => PathBuf::from("."),
    }
}

/// A failed effect goes back on the queue. A failure while handling a failure is only
/// printed: no failure loops.
#[cfg(windows)]
fn report_failure(action: &Action, failure: Action) {
    match (action, failure) {
        (Action::Failed { .. }, Action::Failed { kind, detail }) => {
            println!("zoneclicker: {} failed: {detail}", kind.name());
        }
        (_, failure) => edges::push_action(failure),
    }
}

/// Log, update, run effects for each queued action. Effects may queue more actions.
#[cfg(windows)]
fn handle_actions(mut state: State, log: bool, log_dir: &Path) -> State {
    loop {
        let actions = edges::take_actions();
        if actions.is_empty() {
            return state;
        }
        for action in actions {
            if log {
                if let Err(message) = append_action(log_dir, &action) {
                    // the log cannot log its own failure
                    println!("zoneclicker: note: log write failed: {message}");
                }
            }
            let (new_state, effects) = update(&state, &action);
            state = new_state;
            for effect in &effects {
                if let Some(failure) = edges::run_effect(effect) {
                    report_failure(&action, failure);
                }
            }
        }
    }
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "replay" {
        if let Err(message) = replay(Path::new(&args[2])) {
            eprintln!("{message}");
            std::process::exit(1);
        }
        return;
    }

    println!("zoneclicker (Rust)");
    // Keep this handle for the whole process: it holds the one-instance lock.
    let _instance = match edges::acquire_single_instance() {
        Some(handle) => handle,
        None => fail("zoneclicker is already running (Python or Rust version). Close it first."),
    };
    if let Err(message) = edges::set_dpi_aware() {
        println!("zoneclicker: note: {message}");
    }
    let folder = exe_folder();
    let settings = match load_settings(&folder.join("settings.toml")) {
        Ok(settings) => settings,
        Err(message) => cannot_start(&message),
    };
    if let Err(message) = edges::make_overlay(&settings) {
        cannot_start(&message);
    }
    if let Err(message) = edges::start_hook() {
        cannot_start(&message);
    }
    println!(
        "Ready. Press {} to open. Close this window to quit.",
        settings.hotkeys.join(", ")
    );

    let log_dir = folder.join("log");
    let mut state = State::Hidden;
    loop {
        match edges::next_event() {
            edges::Event::Wake => state = handle_actions(state, settings.log, &log_dir),
            edges::Event::Other => {}
            edges::Event::Quit => break,
        }
    }
    edges::shutdown();
}
