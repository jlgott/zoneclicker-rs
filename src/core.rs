//! Pure state machine: update(state, action) -> (new_state, effects). No IO here.

use std::collections::BTreeSet;

pub const HOME: &str = "asdfghjkl";
pub const QWERTY_ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
pub const QWERTY_LETTERS: &str = "qwertyuiopasdfghjklzxcvbnm";
pub const ARROW_STEP_PX: i32 = 3;
pub const MARGIN_PX: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

// State

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Hidden,
    Grid {
        screen: Rect,
        row: Option<char>,
        trail: Vec<Action>,
    },
    Keyboard {
        screen: Rect,
        key_box: Rect,
        highlighted: Option<char>,
        dx: i32,
        dy: i32,
        trail: Vec<Action>,
    },
    HelpOpen {
        under: Box<State>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailKind {
    Click,
    Draw,
    Screen,
    Overlay,
    Crash,
    Hook,
}

impl FailKind {
    /// The name used in messages and in the log.
    pub fn name(self) -> &'static str {
        match self {
            FailKind::Click => "click",
            FailKind::Draw => "draw",
            FailKind::Screen => "screen",
            FailKind::Overlay => "overlay",
            FailKind::Crash => "crash",
            FailKind::Hook => "hook",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Note,
    Reset,
    Fatal,
}

// Actions: things that happened

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Toggle,
    Letter { ch: char },
    Arrow { dx: i32, dy: i32 },
    Space,
    Enter,
    Escape,
    Help,
    Opened { screen: Rect },
    Failed { kind: FailKind, detail: String },
}

// Effects: things to do

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    QueryScreen,
    SetCapture {
        on: bool,
    },
    DrawGrid {
        screen: Rect,
        row: Option<char>,
    },
    DrawKeyboard {
        screen: Rect,
        key_box: Rect,
        highlighted: Option<char>,
        dx: i32,
        dy: i32,
    },
    DrawHelp {
        screen: Rect,
    },
    Hide,
    Click {
        x: i32,
        y: i32,
        count: i32,
    },
    Report {
        text: String,
    },
    Quit,
}

// Geometry: pure functions, whole-desktop pixels

/// Start and length of cell `index` when `size` pixels split into `count` cells.
pub fn cell_span(start: i32, size: i32, index: i32, count: i32) -> (i32, i32) {
    let first = start + index * size / count;
    let last = start + (index + 1) * size / count;
    (first, last - first)
}

/// The grid box for a row letter and a column letter. None if either is not a home-row letter.
pub fn box_rect(screen: Rect, row_letter: char, col_letter: char) -> Option<Rect> {
    let count = HOME.len() as i32;
    let col = HOME.chars().position(|c| c == col_letter)? as i32;
    let row = HOME.chars().position(|c| c == row_letter)? as i32;
    let (x, w) = cell_span(screen.x, screen.w, col, count);
    let (y, h) = cell_span(screen.y, screen.h, row, count);
    Some(Rect { x, y, w, h })
}

/// Rows are offset like a real keyboard: row 1 half a key right, row 2 one key.
/// None if the letter is not on the keyboard.
pub fn key_rect(key_box: Rect, letter: char, dx: i32, dy: i32) -> Option<Rect> {
    let mut half_units = 0;
    for (index, row) in QWERTY_ROWS.iter().enumerate() {
        half_units = half_units.max(2 * row.len() as i32 + index as i32);
    }
    let half_w = (key_box.w - 2 * MARGIN_PX) / half_units;
    let key_h = (key_box.h - 2 * MARGIN_PX) / QWERTY_ROWS.len() as i32;
    for (index, row) in QWERTY_ROWS.iter().enumerate() {
        if let Some(position) = row.chars().position(|c| c == letter) {
            let x = key_box.x + MARGIN_PX + (2 * position as i32 + index as i32) * half_w + dx;
            let y = key_box.y + MARGIN_PX + index as i32 * key_h + dy;
            return Some(Rect {
                x,
                y,
                w: 2 * half_w,
                h: key_h,
            });
        }
    }
    None
}

pub fn key_center(key_box: Rect, letter: char, dx: i32, dy: i32) -> Option<(i32, i32)> {
    let rect = key_rect(key_box, letter, dx, dy)?;
    Some((rect.x + rect.w / 2, rect.y + rect.h / 2))
}

pub fn inside(screen: Rect, x: i32, y: i32) -> bool {
    screen.x <= x && x < screen.x + screen.w && screen.y <= y && y < screen.y + screen.h
}

/// Limit a nudge so the box shifted by (dx, dy) stays fully inside the screen.
pub fn clamp_nudge(screen: Rect, key_box: Rect, dx: i32, dy: i32) -> (i32, i32) {
    let low_x = screen.x - key_box.x;
    let high_x = screen.x + screen.w - key_box.x - key_box.w;
    let low_y = screen.y - key_box.y;
    let high_y = screen.y + screen.h - key_box.y - key_box.h;
    (dx.min(high_x).max(low_x), dy.min(high_y).max(low_y))
}

// Transitions

pub fn close() -> Vec<Effect> {
    vec![Effect::Hide, Effect::SetCapture { on: false }]
}

fn on_letter(state: &State, ch: char) -> (State, Vec<Effect>) {
    match state {
        State::Grid {
            screen, row: None, ..
        } if HOME.contains(ch) => (
            State::Grid {
                screen: *screen,
                row: Some(ch),
                trail: Vec::new(),
            },
            vec![Effect::DrawGrid {
                screen: *screen,
                row: Some(ch),
            }],
        ),
        State::Grid {
            screen,
            row: Some(row),
            ..
        } if HOME.contains(ch) => match box_rect(*screen, *row, ch) {
            Some(key_box) => (
                State::Keyboard {
                    screen: *screen,
                    key_box,
                    highlighted: None,
                    dx: 0,
                    dy: 0,
                    trail: Vec::new(),
                },
                vec![Effect::DrawKeyboard {
                    screen: *screen,
                    key_box,
                    highlighted: None,
                    dx: 0,
                    dy: 0,
                }],
            ),
            None => (state.clone(), Vec::new()),
        },
        State::Keyboard {
            screen,
            key_box,
            dx,
            dy,
            trail,
            ..
        } if QWERTY_LETTERS.contains(ch) => (
            State::Keyboard {
                screen: *screen,
                key_box: *key_box,
                highlighted: Some(ch),
                dx: *dx,
                dy: *dy,
                trail: trail.clone(),
            },
            vec![Effect::DrawKeyboard {
                screen: *screen,
                key_box: *key_box,
                highlighted: Some(ch),
                dx: *dx,
                dy: *dy,
            }],
        ),
        _ => (state.clone(), Vec::new()),
    }
}

fn on_arrow(state: &State, ax: i32, ay: i32) -> (State, Vec<Effect>) {
    match state {
        State::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
            trail,
        } => {
            let (new_dx, new_dy) = clamp_nudge(
                *screen,
                *key_box,
                dx + ax * ARROW_STEP_PX,
                dy + ay * ARROW_STEP_PX,
            );
            (
                State::Keyboard {
                    screen: *screen,
                    key_box: *key_box,
                    highlighted: *highlighted,
                    dx: new_dx,
                    dy: new_dy,
                    trail: trail.clone(),
                },
                vec![Effect::DrawKeyboard {
                    screen: *screen,
                    key_box: *key_box,
                    highlighted: *highlighted,
                    dx: new_dx,
                    dy: new_dy,
                }],
            )
        }
        _ => (state.clone(), Vec::new()),
    }
}

fn on_click(state: &State, count: i32) -> (State, Vec<Effect>) {
    match state {
        State::Keyboard {
            screen,
            key_box,
            highlighted: Some(letter),
            dx,
            dy,
            ..
        } => match key_center(*key_box, *letter, *dx, *dy) {
            Some((x, y)) if !inside(*screen, x, y) => (
                state.clone(),
                vec![Effect::Report {
                    text: "click point off screen".to_string(),
                }],
            ),
            Some((x, y)) => {
                let mut effects = close();
                effects.push(Effect::Click { x, y, count });
                (State::Hidden, effects)
            }
            None => (state.clone(), Vec::new()),
        },
        _ => (state.clone(), Vec::new()),
    }
}

pub fn level(state: &State) -> i32 {
    match state {
        State::Hidden => 0,
        State::Grid { row: None, .. } => 1,
        State::Grid { .. } => 2,
        State::Keyboard { .. } => 3,
        State::HelpOpen { under } => level(under),
    }
}

pub fn trail_of(state: &State) -> Vec<Action> {
    match state {
        State::Hidden => Vec::new(),
        State::Grid { trail, .. } | State::Keyboard { trail, .. } => trail.clone(),
        State::HelpOpen { under } => trail_of(under),
    }
}

/// Fold the normal update over the trail, starting from Hidden. Effects are dropped.
pub fn rebuild(trail: &[Action]) -> State {
    let mut state = State::Hidden;
    for action in trail {
        let (new_state, _) = update(&state, action);
        state = new_state;
    }
    state
}

/// The effect that draws a Grid or Keyboard. Hidden has nothing to draw, so it hides.
pub fn draw_effect(state: &State) -> Effect {
    match state {
        State::Grid { screen, row, .. } => Effect::DrawGrid {
            screen: *screen,
            row: *row,
        },
        State::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
            ..
        } => Effect::DrawKeyboard {
            screen: *screen,
            key_box: *key_box,
            highlighted: *highlighted,
            dx: *dx,
            dy: *dy,
        },
        State::HelpOpen { under } => draw_effect(under),
        State::Hidden => Effect::Hide,
    }
}

/// Back up one level: the longest trail prefix that rebuilds to a lower level.
pub fn on_escape(state: &State) -> (State, Vec<Effect>) {
    match state {
        State::Hidden => (State::Hidden, Vec::new()),
        State::HelpOpen { under } => ((**under).clone(), vec![draw_effect(under)]),
        State::Grid { row: None, .. } => (State::Hidden, close()),
        State::Grid { trail, .. } | State::Keyboard { trail, .. } => {
            for size in (1..trail.len()).rev() {
                let earlier = rebuild(&trail[..size]);
                let is_drawn = matches!(earlier, State::Grid { .. } | State::Keyboard { .. });
                if level(&earlier) < level(state) && is_drawn {
                    let effect = draw_effect(&earlier);
                    return (earlier, vec![effect]);
                }
            }
            (State::Hidden, close())
        }
    }
}

fn step(state: &State, action: &Action) -> (State, Vec<Effect>) {
    match (state, action) {
        (State::Hidden, Action::Toggle) => (State::Hidden, vec![Effect::QueryScreen]),
        (State::Hidden, Action::Opened { screen }) => (
            State::Grid {
                screen: *screen,
                row: None,
                trail: Vec::new(),
            },
            vec![
                Effect::SetCapture { on: true },
                Effect::DrawGrid {
                    screen: *screen,
                    row: None,
                },
            ],
        ),
        (State::Grid { .. } | State::Keyboard { .. } | State::HelpOpen { .. }, Action::Toggle) => {
            (State::Hidden, close())
        }
        (State::Grid { screen, .. } | State::Keyboard { screen, .. }, Action::Help) => (
            State::HelpOpen {
                under: Box::new(state.clone()),
            },
            vec![Effect::DrawHelp { screen: *screen }],
        ),
        (State::HelpOpen { under }, Action::Help) => ((**under).clone(), vec![draw_effect(under)]),
        (State::Grid { .. } | State::Keyboard { .. }, Action::Letter { ch }) => {
            on_letter(state, *ch)
        }
        (State::Keyboard { .. }, Action::Arrow { dx, dy }) => on_arrow(state, *dx, *dy),
        (State::Keyboard { .. }, Action::Space) => on_click(state, 1),
        (State::Keyboard { .. }, Action::Enter) => on_click(state, 2),
        _ => (state.clone(), Vec::new()),
    }
}

/// The same Grid or Keyboard with a different trail. Other states come back unchanged.
fn with_trail(state: State, new_trail: Vec<Action>) -> State {
    match state {
        State::Grid { screen, row, .. } => State::Grid {
            screen,
            row,
            trail: new_trail,
        },
        State::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
            ..
        } => State::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
            trail: new_trail,
        },
        other => other,
    }
}

/// Add an action; consecutive arrow nudges merge into one entry (deltas summed).
pub fn extend_trail(trail: &[Action], action: &Action) -> Vec<Action> {
    let mut new = trail.to_vec();
    if let (Some(Action::Arrow { dx: px, dy: py }), Action::Arrow { dx, dy }) =
        (trail.last(), action)
    {
        new.pop();
        new.push(Action::Arrow {
            dx: px + dx,
            dy: py + dy,
        });
        return new;
    }
    new.push(action.clone());
    new
}

/// note: tell the user, change nothing. reset: close the overlay. fatal: quit.
pub fn severity(kind: FailKind) -> Severity {
    match kind {
        FailKind::Click | FailKind::Draw => Severity::Note,
        FailKind::Screen | FailKind::Overlay | FailKind::Crash => Severity::Reset,
        FailKind::Hook => Severity::Fatal,
    }
}

/// No retries: report, and reset or quit when the failure is serious.
fn on_failed(state: &State, kind: FailKind, detail: &str) -> (State, Vec<Effect>) {
    let report = Effect::Report {
        text: format!("{} failed: {detail}", kind.name()),
    };
    match severity(kind) {
        Severity::Note => (state.clone(), vec![report]),
        Severity::Reset => {
            let mut effects = close();
            effects.push(report);
            (State::Hidden, effects)
        }
        Severity::Fatal => {
            let mut effects = close();
            effects.push(report);
            effects.push(Effect::Quit);
            (State::Hidden, effects)
        }
    }
}

pub fn update(state: &State, action: &Action) -> (State, Vec<Effect>) {
    if matches!(action, Action::Escape) {
        return on_escape(state);
    }
    if let Action::Failed { kind, detail } = action {
        return on_failed(state, *kind, detail);
    }
    let (new_state, effects) = step(state, action);
    if new_state == *state {
        return (state.clone(), effects); // ignored action: nothing to remember
    }
    match new_state {
        State::Grid { .. } | State::Keyboard { .. } => {
            let trail = extend_trail(&trail_of(state), action);
            (with_trail(new_state, trail), effects)
        }
        _ => (new_state, effects),
    }
}

/// Invariants every reachable state must hold. Returns violations (empty = ok).
pub fn check(state: &State) -> Vec<String> {
    let mut problems = Vec::new();
    match state {
        State::Hidden => {}
        State::Grid { row, .. } => {
            if let Some(row) = row {
                if !HOME.contains(*row) {
                    problems.push(format!("grid row not on the home row: {row:?}"));
                }
            }
        }
        State::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
            ..
        } => {
            if let Some(key) = highlighted {
                if !QWERTY_LETTERS.contains(*key) {
                    problems.push(format!("highlighted key not on the keyboard: {key:?}"));
                }
            }
            if clamp_nudge(*screen, *key_box, *dx, *dy) != (*dx, *dy) {
                problems.push(format!("keyboard off screen: dx={dx} dy={dy}"));
            }
        }
        State::HelpOpen { under } => match **under {
            State::Grid { .. } | State::Keyboard { .. } => problems.extend(check(under)),
            _ => problems.push("help is not over a grid or keyboard".to_string()),
        },
    }
    problems
}

// Key gate: a key's release goes where its press went

/// Which keys the overlay owns (pressed while capturing) and which went to other apps.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Gate {
    pub owned: BTreeSet<u32>,
    pub passed: BTreeSet<u32>,
}

/// Decide whether to swallow one key event. Returns (new gate, swallow).
pub fn gate(g: &Gate, vk: u32, down: bool, capturing: bool) -> (Gate, bool) {
    let mut new = g.clone();
    if down {
        if g.owned.contains(&vk) {
            return (new, true);
        }
        if g.passed.contains(&vk) {
            return (new, false);
        }
        if capturing {
            new.owned.insert(vk);
            return (new, true);
        }
        new.passed.insert(vk);
        return (new, false);
    }
    if g.owned.contains(&vk) {
        new.owned.remove(&vk);
        return (new, true);
    }
    if g.passed.contains(&vk) {
        new.passed.remove(&vk);
        return (new, false);
    }
    (new, false)
}

/// Forget keys that are no longer physically down (their release was lost).
/// Keys the hook swallowed never show as down in GetAsyncKeyState, so when
/// capture turns off (`capture_on` false) `owned` is kept: a still-held owned
/// key must stay swallowed, with its repeats, until its release arrives.
pub fn prune(g: &Gate, down_now: &BTreeSet<u32>, capture_on: bool) -> Gate {
    let owned = if capture_on {
        g.owned.intersection(down_now).copied().collect()
    } else {
        g.owned.clone()
    };
    Gate {
        owned,
        passed: g.passed.intersection(down_now).copied().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };

    fn run(actions: &[Action]) -> (State, Vec<Effect>) {
        let mut state = State::Hidden;
        let mut effects = Vec::new();
        for action in actions {
            let (new_state, new_effects) = update(&state, action);
            state = new_state;
            effects = new_effects;
        }
        (state, effects)
    }

    fn letter(ch: char) -> Action {
        Action::Letter { ch }
    }

    fn opened() -> Action {
        Action::Opened { screen: SCREEN }
    }

    #[test]
    fn box_rect_values() {
        let expected = Rect {
            x: 640,
            y: 240,
            w: 213,
            h: 120,
        };
        assert_eq!(box_rect(SCREEN, 'd', 'f'), Some(expected));
        let offset = Rect {
            x: 100,
            y: 50,
            w: 1000,
            h: 700,
        };
        let last_row = Rect {
            x: 100,
            y: 672,
            w: 111,
            h: 78,
        };
        assert_eq!(box_rect(offset, 'l', 'a'), Some(last_row));
        assert_eq!(box_rect(SCREEN, 'q', 'a'), None);
    }

    #[test]
    fn key_rect_and_center_values() {
        let key_box = box_rect(SCREEN, 'd', 'f').unwrap();
        let q = Rect {
            x: 644,
            y: 244,
            w: 20,
            h: 37,
        };
        let m_moved = Rect {
            x: 787,
            y: 315,
            w: 20,
            h: 37,
        };
        assert_eq!(key_rect(key_box, 'q', 0, 0), Some(q));
        assert_eq!(key_rect(key_box, 'm', 3, -3), Some(m_moved));
        assert_eq!(key_center(key_box, 'g', 0, 0), Some((744, 299)));
        assert_eq!(key_center(key_box, 'g', 6, -3), Some((750, 296)));
        assert_eq!(key_rect(key_box, '1', 0, 0), None);
    }

    #[test]
    fn open_then_two_letters_gives_keyboard() {
        let (state, effects) = run(&[opened(), letter('d'), letter('f')]);
        let key_box = Rect {
            x: 640,
            y: 240,
            w: 213,
            h: 120,
        };
        let expected_trail = vec![opened(), letter('d'), letter('f')];
        assert_eq!(
            state,
            State::Keyboard {
                screen: SCREEN,
                key_box,
                highlighted: None,
                dx: 0,
                dy: 0,
                trail: expected_trail,
            }
        );
        assert_eq!(
            effects,
            vec![Effect::DrawKeyboard {
                screen: SCREEN,
                key_box,
                highlighted: None,
                dx: 0,
                dy: 0,
            }]
        );
    }

    #[test]
    fn escape_backs_up_one_level_at_a_time() {
        let (keyboard, _) = run(&[opened(), letter('d'), letter('f'), letter('g')]);
        assert_eq!(level(&keyboard), 3);
        let (row_grid, effects) = update(&keyboard, &Action::Escape);
        assert_eq!(
            row_grid,
            State::Grid {
                screen: SCREEN,
                row: Some('d'),
                trail: vec![opened(), letter('d')],
            }
        );
        assert_eq!(
            effects,
            vec![Effect::DrawGrid {
                screen: SCREEN,
                row: Some('d'),
            }]
        );
        let (empty_grid, _) = update(&row_grid, &Action::Escape);
        assert_eq!(
            empty_grid,
            State::Grid {
                screen: SCREEN,
                row: None,
                trail: vec![opened()],
            }
        );
        let (hidden, effects) = update(&empty_grid, &Action::Escape);
        assert_eq!(hidden, State::Hidden);
        assert_eq!(effects, close());
        let (still_hidden, effects) = update(&hidden, &Action::Escape);
        assert_eq!(still_hidden, State::Hidden);
        assert_eq!(effects, Vec::new());
    }

    #[test]
    fn arrow_moves_keyboard_and_click_follows() {
        let (state, effects) = run(&[
            opened(),
            letter('d'),
            letter('f'),
            letter('g'),
            Action::Arrow { dx: 1, dy: 0 },
        ]);
        assert!(matches!(state, State::Keyboard { dx: 3, dy: 0, .. }));
        assert_eq!(effects.len(), 1);
        let (hidden, effects) = update(&state, &Action::Space);
        assert_eq!(hidden, State::Hidden);
        assert_eq!(
            effects,
            vec![
                Effect::Hide,
                Effect::SetCapture { on: false },
                Effect::Click {
                    x: 747,
                    y: 299,
                    count: 1
                },
            ]
        );
    }

    #[test]
    fn click_without_highlight_does_nothing() {
        let (state, _) = run(&[opened(), letter('d'), letter('f')]);
        let (same, effects) = update(&state, &Action::Enter);
        // An ignored action is not remembered in the trail.
        assert!(matches!(
            same,
            State::Keyboard {
                highlighted: None,
                ..
            }
        ));
        assert_eq!(level(&same), 3);
        assert_eq!(effects, Vec::new());
    }

    const CTRL: u32 = 0xA2;
    const LETTER: u32 = 0x41;
    const ENTER: u32 = 0x0D;

    /// Run (vk, down, capturing) events through the gate; return the swallow flags.
    fn feed(events: &[(u32, bool, bool)]) -> Vec<bool> {
        let mut g = Gate::default();
        let mut out = Vec::new();
        for (vk, down, capturing) in events {
            let (new_gate, swallow) = gate(&g, *vk, *down, *capturing);
            g = new_gate;
            out.push(swallow);
        }
        out
    }

    #[test]
    fn modifier_held_across_open_passes_its_release() {
        assert_eq!(
            feed(&[(CTRL, true, false), (CTRL, false, true)]),
            [false, false]
        );
    }

    #[test]
    fn letter_pressed_in_overlay_release_after_close_is_swallowed() {
        assert_eq!(
            feed(&[(LETTER, true, true), (LETTER, false, false)]),
            [true, true]
        );
    }

    #[test]
    fn held_enter_repeats_after_close_are_swallowed() {
        let events = [
            (ENTER, true, true),
            (ENTER, true, false),
            (ENTER, true, false),
            (ENTER, false, false),
        ];
        assert_eq!(feed(&events), [true, true, true, true]);
    }

    #[test]
    fn repeat_of_outside_key_during_capture_passes() {
        let events = [
            (LETTER, true, false),
            (LETTER, true, true),
            (LETTER, false, true),
        ];
        assert_eq!(feed(&events), [false, false, false]);
    }

    #[test]
    fn plain_typing_with_capture_off_passes() {
        let events = [
            (LETTER, true, false),
            (LETTER, false, false),
            (ENTER, true, false),
        ];
        assert_eq!(feed(&events), [false, false, false]);
    }

    #[test]
    fn gate_forgets_key_after_release() {
        let g = Gate::default();
        let (g, _) = gate(&g, LETTER, true, true);
        let (g, _) = gate(&g, LETTER, false, true);
        assert_eq!(g, Gate::default());
    }

    #[test]
    fn stray_release_passes() {
        assert_eq!(feed(&[(LETTER, false, true)]), [false]);
    }

    #[test]
    fn escape_goes_back_one_level_as_before() {
        let opened_keys = [opened(), letter('d'), letter('f'), letter('k')];
        let (state, _) = run(&opened_keys);
        assert!(matches!(state, State::Keyboard { .. }));
        let (back, _) = update(&state, &Action::Escape);
        let (expected, _) = run(&opened_keys[..2]);
        assert_eq!(back, expected);
        assert!(matches!(back, State::Grid { .. }));
    }

    #[test]
    fn many_arrows_keep_trail_small_and_escape_is_fast() {
        let (mut state, _) = run(&[opened(), letter('d'), letter('f'), letter('k')]);
        for _ in 0..20_000 {
            let (next, _) = update(&state, &Action::Arrow { dx: 1, dy: 0 });
            state = next;
        }
        assert!(trail_of(&state).len() < 10);
        match &state {
            State::Keyboard { dx, key_box, .. } => {
                assert_eq!(*dx, SCREEN.w - key_box.x - key_box.w); // clamped
            }
            other => panic!("expected Keyboard, got {other:?}"),
        }
        let (back, _) = update(&state, &Action::Escape);
        assert!(matches!(back, State::Grid { .. }));
    }

    #[test]
    fn ignored_actions_are_not_remembered() {
        let (state, _) = run(&[opened(), letter('d')]);
        let before = trail_of(&state);
        let (state, _) = update(&state, &Action::Enter);
        let (state, _) = update(&state, &letter('1'));
        assert_eq!(trail_of(&state), before);
    }

    const BOX: Rect = Rect {
        x: 100,
        y: 200,
        w: 50,
        h: 40,
    };

    #[test]
    fn clamp_inside_is_unchanged() {
        assert_eq!(clamp_nudge(SCREEN, BOX, 10, -20), (10, -20));
    }

    #[test]
    fn clamp_far_nudges_stop_at_each_edge() {
        assert_eq!(clamp_nudge(SCREEN, BOX, 5000, 5000), (1770, 840));
        assert_eq!(clamp_nudge(SCREEN, BOX, -5000, -5000), (-100, -200));
    }

    #[test]
    fn arrows_cannot_push_the_keyboard_off_screen() {
        let (mut state, _) = run(&[opened(), letter('l'), letter('l'), letter('p')]);
        for _ in 0..1000 {
            let (next, _) = update(&state, &Action::Arrow { dx: 1, dy: 1 });
            state = next;
        }
        assert_eq!(check(&state), Vec::<String>::new());
        match &state {
            State::Keyboard {
                key_box, dx, dy, ..
            } => assert_eq!(
                (key_box.x + dx + key_box.w, key_box.y + dy + key_box.h),
                (1920, 1080)
            ),
            other => panic!("expected Keyboard, got {other:?}"),
        }
    }

    #[test]
    fn reachable_states_are_ok() {
        let (state, _) = run(&[opened(), letter('d'), letter('f'), letter('q')]);
        assert_eq!(check(&state), Vec::<String>::new());
        let grid = State::Grid {
            screen: SCREEN,
            row: None,
            trail: Vec::new(),
        };
        assert_eq!(
            check(&State::HelpOpen {
                under: Box::new(grid)
            }),
            Vec::<String>::new()
        );
    }

    #[test]
    fn each_violation_is_named() {
        let key_box = Rect {
            x: 100,
            y: 100,
            w: 90,
            h: 90,
        };
        let bad_row = State::Grid {
            screen: SCREEN,
            row: Some('z'),
            trail: Vec::new(),
        };
        let keyboard = |highlighted, dx| State::Keyboard {
            screen: SCREEN,
            key_box,
            highlighted,
            dx,
            dy: 0,
            trail: Vec::new(),
        };
        assert_eq!(check(&bad_row).len(), 1);
        assert_eq!(check(&keyboard(Some('1'), 0)).len(), 1);
        assert_eq!(check(&keyboard(None, 9999)).len(), 1);
    }

    #[test]
    fn click_off_screen_is_reported_not_sent() {
        let state = State::Keyboard {
            screen: SCREEN,
            key_box: Rect {
                x: 100,
                y: 100,
                w: 90,
                h: 90,
            },
            highlighted: Some('p'),
            dx: 9999,
            dy: 0,
            trail: Vec::new(),
        };
        let (new_state, effects) = update(&state, &Action::Space);
        assert_eq!(new_state, state);
        assert_eq!(
            effects,
            vec![Effect::Report {
                text: "click point off screen".to_string()
            }]
        );
    }

    const KINDS: [FailKind; 6] = [
        FailKind::Click,
        FailKind::Draw,
        FailKind::Screen,
        FailKind::Overlay,
        FailKind::Crash,
        FailKind::Hook,
    ];

    fn failed(kind: FailKind, detail: &str) -> Action {
        Action::Failed {
            kind,
            detail: detail.to_string(),
        }
    }

    fn report(text: &str) -> Effect {
        Effect::Report {
            text: text.to_string(),
        }
    }

    #[test]
    fn severity_of_every_kind() {
        let got: Vec<Severity> = KINDS.iter().map(|kind| severity(*kind)).collect();
        let expected = vec![
            Severity::Note,
            Severity::Note,
            Severity::Reset,
            Severity::Reset,
            Severity::Reset,
            Severity::Fatal,
        ];
        assert_eq!(got, expected);
    }

    #[test]
    fn note_reports_and_changes_nothing() {
        let (state, _) = run(&[opened(), letter('d')]);
        let (new_state, effects) = update(&state, &failed(FailKind::Click, "boom"));
        assert_eq!(new_state, state);
        assert_eq!(effects, vec![report("click failed: boom")]);
    }

    #[test]
    fn reset_hides_and_stops_capture() {
        let (state, _) = run(&[opened(), letter('d')]);
        let (new_state, effects) = update(&state, &failed(FailKind::Screen, "no monitor"));
        assert_eq!(new_state, State::Hidden);
        assert_eq!(
            effects,
            vec![
                Effect::Hide,
                Effect::SetCapture { on: false },
                report("screen failed: no monitor")
            ]
        );
    }

    #[test]
    fn fatal_also_quits() {
        let (new_state, effects) = update(&State::Hidden, &failed(FailKind::Hook, "stopped"));
        assert_eq!(new_state, State::Hidden);
        assert_eq!(
            effects,
            vec![
                Effect::Hide,
                Effect::SetCapture { on: false },
                report("hook failed: stopped"),
                Effect::Quit
            ]
        );
    }

    #[test]
    fn failed_never_enters_the_trail() {
        let (state, _) = run(&[opened(), letter('d')]);
        let before = trail_of(&state);
        let (state, _) = update(&state, &failed(FailKind::Draw, "x"));
        assert_eq!(trail_of(&state), before);
    }

    /// A tiny deterministic generator (splitmix64), so every seed replays the same run.
    struct Rng(u64);

    impl Rng {
        fn new(seed: u64) -> Rng {
            Rng(seed)
        }

        fn below(&mut self, count: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % count
        }
    }

    const SCREENS: [Rect; 2] = [
        Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        },
        Rect {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1080,
        },
    ];
    const STEPS: usize = 200;

    fn random_action(rng: &mut Rng) -> Action {
        match rng.below(9) {
            0 => Action::Toggle,
            1 => Action::Letter {
                ch: (b'a' + rng.below(26) as u8) as char,
            },
            2 => {
                let sign = if rng.below(2) == 0 { -1 } else { 1 };
                if rng.below(2) == 0 {
                    Action::Arrow { dx: sign, dy: 0 }
                } else {
                    Action::Arrow { dx: 0, dy: sign }
                }
            }
            3 => Action::Space,
            4 => Action::Enter,
            5 => Action::Escape,
            6 => Action::Help,
            7 => Action::Opened {
                screen: SCREENS[rng.below(2) as usize],
            },
            _ => failed(KINDS[rng.below(6) as usize], "x"),
        }
    }

    fn screen_of(state: &State) -> Option<Rect> {
        match state {
            State::Hidden => None,
            State::HelpOpen { under } => screen_of(under),
            State::Grid { screen, .. } | State::Keyboard { screen, .. } => Some(*screen),
        }
    }

    /// Rules one step must obey. Returns what was broken.
    fn rule_problems(
        before: &State,
        action: &Action,
        after: &State,
        effects: &[Effect],
    ) -> Vec<String> {
        let mut problems: Vec<String> = check(after)
            .iter()
            .map(|problem| format!("check: {problem}"))
            .collect();
        for effect in effects {
            if let Effect::Click { x, y, .. } = effect {
                match screen_of(before) {
                    Some(screen) if inside(screen, *x, *y) => {}
                    _ => problems.push(format!("click off screen: {effect:?}")),
                }
            }
        }
        match action {
            Action::Escape => match before {
                State::HelpOpen { under } => {
                    if after != &**under {
                        problems.push("escape from help must return to under".to_string());
                    }
                }
                State::Hidden => {
                    if after != before {
                        problems.push("escape from hidden must stay hidden".to_string());
                    }
                }
                _ => {
                    if level(after) >= level(before) {
                        problems.push("escape must drop a level".to_string());
                    }
                }
            },
            Action::Failed { kind, .. } => match severity(*kind) {
                Severity::Note => {
                    if after != before {
                        problems.push("note changed the state".to_string());
                    }
                }
                Severity::Reset | Severity::Fatal => {
                    if *after != State::Hidden
                        || !effects.contains(&Effect::SetCapture { on: false })
                    {
                        problems.push("reset must hide and stop capture".to_string());
                    }
                    let quits = effects.contains(&Effect::Quit);
                    if quits != (severity(*kind) == Severity::Fatal) {
                        problems.push("only fatal quits".to_string());
                    }
                }
            },
            _ => {}
        }
        problems
    }

    #[test]
    fn random_runs_keep_every_rule() {
        for seed in 0..500 {
            let mut rng = Rng::new(seed);
            let mut state = State::Hidden;
            let mut capturing = false;
            for step in 0..STEPS {
                let action = random_action(&mut rng);
                let (after, effects) = update(&state, &action);
                for effect in &effects {
                    if let Effect::SetCapture { on } = effect {
                        capturing = *on;
                    }
                }
                let mut problems = rule_problems(&state, &action, &after, &effects);
                if capturing != (after != State::Hidden) {
                    problems.push(format!("capturing={capturing} but state is {after:?}"));
                }
                assert!(
                    problems.is_empty(),
                    "seed={seed} step={step} action={action:?}: {problems:?}"
                );
                state = after;
            }
        }
    }

    #[test]
    fn prune_drops_released_keys_and_keeps_held_ones() {
        let g = Gate {
            owned: BTreeSet::from([CTRL, LETTER]),
            passed: BTreeSet::from([ENTER, 0x10]),
        };
        let expected = Gate {
            owned: BTreeSet::from([LETTER]),
            passed: BTreeSet::from([ENTER]),
        };
        assert_eq!(prune(&g, &BTreeSet::from([LETTER, ENTER]), true), expected);
    }

    #[test]
    fn prune_with_nothing_down_empties_the_gate() {
        let g = Gate {
            owned: BTreeSet::from([CTRL]),
            passed: BTreeSet::from([LETTER]),
        };
        assert_eq!(prune(&g, &BTreeSet::new(), true), Gate::default());
    }

    #[test]
    fn prune_when_capture_turns_off_keeps_owned_and_prunes_passed() {
        let g = Gate {
            owned: BTreeSet::from([CTRL]),
            passed: BTreeSet::from([LETTER]),
        };
        let expected = Gate {
            owned: BTreeSet::from([CTRL]),
            passed: BTreeSet::new(),
        };
        assert_eq!(prune(&g, &BTreeSet::new(), false), expected);
    }

    #[test]
    fn held_enter_stays_swallowed_after_capture_closes() {
        let (g, swallow) = gate(&Gate::default(), ENTER, true, true);
        assert!(swallow);
        let g = prune(&g, &BTreeSet::new(), false);
        let (g, swallow) = gate(&g, ENTER, true, false);
        assert!(swallow);
        let (g, swallow) = gate(&g, ENTER, true, false);
        assert!(swallow);
        let (g, swallow) = gate(&g, ENTER, false, false);
        assert!(swallow);
        assert_eq!(g, Gate::default());
    }
}
