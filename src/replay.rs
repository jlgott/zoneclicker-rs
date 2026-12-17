//! Replay a log file through update. Prints each step. Runs no effects.

use crate::core::{update, State};
use crate::log::parse_action;
use std::path::Path;

pub fn replay(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut state = State::Hidden;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let action = parse_action(line).map_err(|error| format!("line {number}: {error}"))?;
        let (new_state, effects) = update(&state, &action);
        state = new_state;
        println!("{number}. {action:?}");
        println!("   state:   {state:?}");
        println!("   effects: {effects:?}");
    }
    Ok(())
}
