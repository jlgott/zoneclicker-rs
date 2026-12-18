//! The Windows edges: all IO for Windows. Keyboard hook, overlay windows, drawing, mouse.
//! One thread. Edges post Actions to one queue; main takes them and runs `update`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::io::Write;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW,
    GetStockObject, InvalidateRect, MonitorFromPoint, Rectangle, SelectObject, SetBkMode,
    SetTextColor, UpdateWindow, HDC, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, NULL_BRUSH,
    PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetCursorPos, SetLayeredWindowAttributes,
    SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, HHOOK,
    HWND_TOPMOST, KBDLLHOOKSTRUCT, LWA_ALPHA, LWA_COLORKEY, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, WH_KEYBOARD_LL, WM_APP, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SYSKEYDOWN, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use zoneclicker::core::{
    box_rect, gate, key_rect, prune, Action, Effect, FailKind, Gate, Rect, HOME, QWERTY_ROWS,
};
use zoneclicker::settings::{Colors, Settings};

const KEY_COLOR: COLORREF = 0x0001_0101; // drawn see-through on the drawing window
const OUTLINE_COLOR: COLORREF = 0x0040_4040; // the dark edge of the text
const LLKHF_INJECTED: u32 = 0x10;
const CLASS_NAME: &str = "zoneclicker_overlay";
const MUTEX_NAME: &str = "Local\\zoneclicker"; // the Python version uses the same name

// What the drawing window shows right now

#[derive(Clone, Debug)]
enum Scene {
    Grid {
        screen: Rect,
        row: Option<char>,
    },
    Keyboard {
        screen: Rect,
        key_box: Rect,
        highlighted: Option<char>,
        dx: i32,
        dy: i32,
    },
    Help {
        screen: Rect,
    },
}

#[derive(Clone, Copy)]
enum Anchor {
    West,
    East,
    Center,
}

// The one global: hook procs and window procs cannot take arguments.

struct App {
    queue: VecDeque<Action>,
    capture: bool,
    gate: Gate,
    hotkeys_down: Vec<u32>,
    hotkeys: Vec<String>,
    hotkey_vks: Vec<u32>,
    colors: Colors,
    wash: HWND,
    draw: HWND,
    scene: Option<Scene>,
    visible: bool,
    hook: HHOOK,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Main loop events.
pub enum Event {
    /// An action was queued: call `take_actions`.
    Wake,
    /// Some other message, already handled.
    Other,
    Quit,
}

// Small reads and writes of APP. Each borrows briefly and lets go before returning.

fn draw_window() -> HWND {
    APP.with(|cell| match cell.borrow().as_ref() {
        Some(app) => app.draw,
        None => null_mut(),
    })
}

pub fn push_action(action: Action) {
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.queue.push_back(action);
        }
    });
    wake(draw_window());
}

fn wake(hwnd: HWND) {
    // SAFETY: posting a plain message to our own window.
    unsafe {
        PostMessageW(hwnd, WM_APP, 0, 0);
    }
}

pub fn take_actions() -> Vec<Action> {
    APP.with(|cell| match cell.borrow_mut().as_mut() {
        Some(app) => app.queue.drain(..).collect(),
        None => Vec::new(),
    })
}

fn set_capture(on: bool) {
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.capture = on;
            forget_released(&mut app.gate, on);
        }
    });
}

/// Drop gate keys that are no longer physically down (a release was lost).
fn forget_released(g: &mut Gate, capture_on: bool) {
    let tracked: Vec<u32> = g.owned.union(&g.passed).copied().collect();
    let mut down_now = BTreeSet::new();
    for vk in tracked {
        // SAFETY: GetAsyncKeyState only reads the key state for a virtual-key code.
        let state = unsafe { GetAsyncKeyState(vk as i32) };
        if state as u16 & 0x8000 != 0 {
            down_now.insert(vk);
        }
    }
    *g = prune(g, &down_now, capture_on);
}

fn set_scene(scene: Option<Scene>) {
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.scene = scene;
        }
    });
}

fn set_visible(visible: bool) {
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.visible = visible;
        }
    });
}

/// (wash window, drawing window, visible)
fn overlay_state() -> (HWND, HWND, bool) {
    APP.with(|cell| match cell.borrow().as_ref() {
        Some(app) => (app.wash, app.draw, app.visible),
        None => (null_mut(), null_mut(), false),
    })
}

// Screen

fn win_error() -> String {
    // SAFETY: plain call, no pointers.
    let code = unsafe { GetLastError() };
    format!("win32 error {code}")
}

fn failed(kind: FailKind, detail: String) -> Action {
    Action::Failed { kind, detail }
}

/// Err is only worth a note: the grid still works without it.
pub fn set_dpi_aware() -> Result<(), String> {
    // SAFETY: plain call, no pointers.
    let done = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if done == 0 {
        return Err(format!("DPI awareness not set ({})", win_error()));
    }
    Ok(())
}

/// Rect of one monitor in whole-desktop pixels. Later: call it for every monitor.
fn primary_monitor_rect() -> Result<Rect, Action> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        rcWork: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        dwFlags: 0,
    };
    // SAFETY: `info` is a valid MONITORINFO with cbSize set.
    let found = unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info)
    };
    if found == 0 {
        let detail = format!("GetMonitorInfoW failed ({})", win_error());
        return Err(failed(FailKind::Screen, detail));
    }
    let r = info.rcMonitor;
    Ok(Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    })
}

// Single instance

/// Take the named mutex. Returns its handle (keep it for the whole process),
/// or None if another zoneclicker is already running.
pub fn acquire_single_instance() -> Option<HANDLE> {
    let name = wide(MUTEX_NAME);
    // SAFETY: `name` is a valid zero-ended string. GetLastError is read right after.
    let (handle, error) = unsafe {
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        (handle, GetLastError())
    };
    if error == ERROR_ALREADY_EXISTS {
        return None;
    }
    Some(handle)
}

// Keyboard hook

fn action_for_vk(vk: u32) -> Option<Action> {
    match vk {
        0x1B => Some(Action::Escape),
        0x0D => Some(Action::Enter),
        0x20 => Some(Action::Space),
        0xBF => Some(Action::Help),
        0x25 => Some(Action::Arrow { dx: -1, dy: 0 }),
        0x26 => Some(Action::Arrow { dx: 0, dy: -1 }),
        0x27 => Some(Action::Arrow { dx: 1, dy: 0 }),
        0x28 => Some(Action::Arrow { dx: 0, dy: 1 }),
        0x41..=0x5A => {
            let ch = (vk as u8 as char).to_ascii_lowercase();
            Some(Action::Letter { ch })
        }
        _ => None,
    }
}

/// Decide what to do with one key. Returns true if the key must be swallowed.
/// Queues an action if the key makes one.
fn on_key(app: &mut App, vk: u32, is_down: bool) -> bool {
    if app.hotkey_vks.contains(&vk) {
        if is_down && !app.hotkeys_down.contains(&vk) {
            app.queue.push_back(Action::Toggle); // key repeat must not toggle again
        }
        if is_down {
            if !app.hotkeys_down.contains(&vk) {
                app.hotkeys_down.push(vk);
            }
        } else {
            app.hotkeys_down.retain(|held| *held != vk);
        }
        return true;
    }
    let (new_gate, swallow) = gate(&app.gate, vk, is_down, app.capture);
    app.gate = new_gate;
    if swallow && is_down && app.capture {
        if let Some(action) = action_for_vk(vk) {
            app.queue.push_back(action);
        }
    }
    swallow
}

/// The Windows hook proc. Must return fast: it only queues actions.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(null_mut(), code, wparam, lparam);
    }
    // SAFETY: for WH_KEYBOARD_LL with code >= 0, lparam points to a KBDLLHOOKSTRUCT.
    let key = &*(lparam as *const KBDLLHOOKSTRUCT);
    let is_down = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
    if key.flags & LLKHF_INJECTED != 0 {
        return CallNextHookEx(null_mut(), code, wparam, lparam);
    }
    let decision = APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => match guard.as_mut() {
            Some(app) => {
                let before = app.queue.len();
                let swallow = on_key(app, key.vkCode, is_down);
                Some((swallow, app.queue.len() > before, app.draw))
            }
            None => None,
        },
        Err(_) => None,
    });
    match decision {
        Some((swallow, queued, draw)) => {
            if queued {
                wake(draw);
            }
            if swallow {
                return 1;
            }
            CallNextHookEx(null_mut(), code, wparam, lparam)
        }
        None => CallNextHookEx(null_mut(), code, wparam, lparam),
    }
}

pub fn start_hook() -> Result<(), String> {
    // SAFETY: hook_proc has the right signature and lives for the whole program.
    let hook = unsafe {
        let module = GetModuleHandleW(null());
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0)
    };
    if hook.is_null() {
        return Err(format!(
            "cannot install the keyboard hook ({})",
            win_error()
        ));
    }
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.hook = hook;
        }
    });
    Ok(())
}

// Overlay: a wash window with the drawing window lifted above it

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// "#rrggbb" to a Windows colour. Settings already checked the text.
fn rgb(hex: &str) -> COLORREF {
    let digits = hex.trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16).unwrap_or(0);
    let red = (value >> 16) & 0xFF;
    let green = (value >> 8) & 0xFF;
    let blue = value & 0xFF;
    red | (green << 8) | (blue << 16)
}

fn alpha_byte(opacity: f64) -> u8 {
    (opacity * 255.0).round() as u8
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            paint_window(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn register_class() -> Result<(), String> {
    let class_name = wide(CLASS_NAME);
    // SAFETY: a zeroed WNDCLASSW with the fields we need filled in.
    let registered = unsafe {
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = GetModuleHandleW(null());
        class.lpszClassName = class_name.as_ptr();
        RegisterClassW(&class)
    };
    if registered == 0 {
        return Err(format!(
            "overlay window failed: cannot register the window class ({})",
            win_error()
        ));
    }
    Ok(())
}

fn create_window() -> Result<HWND, String> {
    let class_name = wide(CLASS_NAME);
    let title = wide("zoneclicker");
    let style =
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    // SAFETY: the class is registered; the strings outlive the call.
    let hwnd = unsafe {
        CreateWindowExW(
            style,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            100,
            100,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if hwnd.is_null() {
        return Err(format!(
            "overlay window failed: cannot create a window ({})",
            win_error()
        ));
    }
    Ok(hwnd)
}

pub fn make_overlay(settings: &Settings) -> Result<(), String> {
    let app = App {
        queue: VecDeque::new(),
        capture: false,
        gate: Gate::default(),
        hotkeys_down: Vec::new(),
        hotkeys: settings.hotkeys.clone(),
        hotkey_vks: settings.hotkey_vks.clone(),
        colors: settings.colors.clone(),
        wash: null_mut(),
        draw: null_mut(),
        scene: None,
        visible: false,
        hook: null_mut(),
    };
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    register_class()?;
    let wash = create_window()?;
    let draw = create_window()?;
    let wash_alpha = alpha_byte(settings.colors.wash_opacity);
    let draw_alpha = alpha_byte(settings.colors.draw_opacity);
    // SAFETY: both handles are windows we just created.
    let (wash_set, draw_set) = unsafe {
        (
            SetLayeredWindowAttributes(wash, 0, wash_alpha, LWA_ALPHA),
            SetLayeredWindowAttributes(draw, KEY_COLOR, draw_alpha, LWA_COLORKEY | LWA_ALPHA),
        )
    };
    if wash_set == 0 || draw_set == 0 {
        return Err(format!(
            "overlay window failed: cannot set transparency ({})",
            win_error()
        ));
    }
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.wash = wash;
            app.draw = draw;
        }
    });
    Ok(())
}

fn show(screen: Rect) -> Result<(), Action> {
    let (wash, draw, visible) = overlay_state();
    if visible {
        return Ok(());
    }
    // SAFETY: both handles are our windows. No APP borrow is held here.
    let (wash_shown, draw_shown) = unsafe {
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        (
            SetWindowPos(
                wash,
                HWND_TOPMOST,
                screen.x,
                screen.y,
                screen.w,
                screen.h,
                flags,
            ),
            SetWindowPos(
                draw,
                HWND_TOPMOST,
                screen.x,
                screen.y,
                screen.w,
                screen.h,
                flags,
            ),
        )
    };
    if wash_shown == 0 || draw_shown == 0 {
        let detail = format!("show failed: SetWindowPos failed ({})", win_error());
        return Err(failed(FailKind::Overlay, detail));
    }
    set_visible(true);
    Ok(())
}

fn hide() {
    let (wash, draw, _) = overlay_state();
    // SAFETY: both handles are our windows. No APP borrow is held here.
    unsafe {
        ShowWindow(draw, SW_HIDE);
        ShowWindow(wash, SW_HIDE);
    }
    set_visible(false);
    set_scene(None);
}

/// Remember the scene, make sure the windows are up, and repaint the drawing window.
fn draw_scene(screen: Rect, scene: Scene) -> Result<(), Action> {
    set_scene(Some(scene));
    show(screen)?;
    let (_, draw, _) = overlay_state();
    // SAFETY: draw is our window. No APP borrow is held: the paint re-enters window_proc.
    let (invalidated, updated) = unsafe { (InvalidateRect(draw, null(), 1), UpdateWindow(draw)) };
    if invalidated == 0 || updated == 0 {
        let detail = format!("repaint failed ({})", win_error());
        return Err(failed(FailKind::Draw, detail));
    }
    Ok(())
}

// Painting

/// Everything WM_PAINT needs, copied out of APP so no borrow is held while drawing.
struct PaintData {
    is_draw: bool,
    scene: Option<Scene>,
    colors: Colors,
    hotkeys: Vec<String>,
}

fn paint_data(hwnd: HWND) -> Option<PaintData> {
    APP.with(|cell| match cell.try_borrow() {
        Ok(guard) => guard.as_ref().map(|app| PaintData {
            is_draw: app.draw == hwnd,
            scene: app.scene.clone(),
            colors: app.colors.clone(),
            hotkeys: app.hotkeys.clone(),
        }),
        Err(_) => None,
    })
}

struct Canvas {
    hdc: HDC,
    colors: Colors,
    hotkeys: Vec<String>,
}

fn paint_window(hwnd: HWND) {
    let data = paint_data(hwnd);
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: a zeroed PAINTSTRUCT is what BeginPaint expects to fill in.
    let (hdc, ps) = unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        GetClientRect(hwnd, &mut client);
        (hdc, ps)
    };
    if let Some(data) = data {
        if data.is_draw {
            paint_scene(hdc, client, data);
        } else {
            fill_rect(hdc, &client, rgb(&data.colors.wash));
        }
    }
    // SAFETY: ends the paint begun above.
    unsafe {
        EndPaint(hwnd, &ps);
    }
}

/// Draw the scene into a memory bitmap, then copy it over in one go (no flicker).
fn paint_scene(hdc: HDC, client: RECT, data: PaintData) {
    let (w, h) = (client.right, client.bottom);
    // SAFETY: the memory DC and bitmap are deleted below.
    let (memory, bitmap, old) = unsafe {
        let memory = CreateCompatibleDC(hdc);
        let bitmap = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(memory, bitmap);
        (memory, bitmap, old)
    };
    if memory.is_null() || bitmap.is_null() {
        // SAFETY: frees whichever of the two was made. Nothing was selected into the DC.
        unsafe {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !memory.is_null() {
                DeleteDC(memory);
            }
        }
        let detail = format!("cannot make a drawing bitmap ({})", win_error());
        push_action(failed(FailKind::Draw, detail));
        return;
    }
    fill_rect(memory, &client, KEY_COLOR);
    let canvas = Canvas {
        hdc: memory,
        colors: data.colors,
        hotkeys: data.hotkeys,
    };
    match data.scene {
        Some(Scene::Grid { screen, row }) => draw_grid(&canvas, screen, row),
        Some(Scene::Keyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
        }) => draw_keyboard(&canvas, screen, key_box, highlighted, dx, dy),
        Some(Scene::Help { screen }) => draw_help(&canvas, screen),
        None => {}
    }
    // SAFETY: copies the finished picture, then frees what we made.
    let (copied, error) = unsafe {
        let copied = BitBlt(hdc, 0, 0, w, h, memory, 0, 0, SRCCOPY);
        let error = win_error();
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        (copied, error)
    };
    if copied == 0 {
        push_action(failed(FailKind::Draw, format!("BitBlt failed ({error})")));
    }
}

fn fill_rect(hdc: HDC, area: &RECT, color: COLORREF) {
    // SAFETY: the brush is deleted right after use.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(hdc, area, brush);
        DeleteObject(brush);
    }
}

/// A rectangle with an outline, filled or see-through.
fn draw_box(canvas: &Canvas, area: Rect, fill: Option<COLORREF>) {
    let line = rgb(&canvas.colors.line);
    // SAFETY: every pen and brush made here is deleted before returning.
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, line);
        let brush = match fill {
            Some(color) => CreateSolidBrush(color),
            None => GetStockObject(NULL_BRUSH),
        };
        let old_pen = SelectObject(canvas.hdc, pen);
        let old_brush = SelectObject(canvas.hdc, brush);
        Rectangle(canvas.hdc, area.x, area.y, area.x + area.w, area.y + area.h);
        SelectObject(canvas.hdc, old_pen);
        SelectObject(canvas.hdc, old_brush);
        DeleteObject(pen);
        if fill.is_some() {
            DeleteObject(brush);
        }
    }
}

fn draw_text_once(canvas: &Canvas, x: i32, y: i32, text: &[u16], size: i32, anchor: Anchor) {
    let (left, right, flags) = match anchor {
        Anchor::West => (x, x + 2000, 0x0000),          // DT_LEFT
        Anchor::East => (x - 2000, x, 0x0002),          // DT_RIGHT
        Anchor::Center => (x - 1000, x + 1000, 0x0001), // DT_CENTER
    };
    let mut area = RECT {
        left,
        top: y - size,
        right,
        bottom: y + size,
    };
    let single_line_centred = 0x0020 | 0x0004; // DT_SINGLELINE | DT_VCENTER
    let no_clip_no_prefix = 0x0100 | 0x0800; // DT_NOCLIP | DT_NOPREFIX
                                             // SAFETY: `text` and `area` are valid for the call.
    unsafe {
        DrawTextW(
            canvas.hdc,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            flags | single_line_centred | no_clip_no_prefix,
        );
    }
}

/// Light text with a dark outline, so it reads on any background.
fn draw_text(canvas: &Canvas, x: i32, y: i32, text: &str, size: i32, anchor: Anchor) {
    let face = wide("Segoe UI");
    let letters: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: the font is deleted below. Not anti-aliased: smoothed edges would blend
    // with the see-through colour and leave dark fringes.
    let (font, old) = unsafe {
        let font = CreateFontW(-size, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 3, 0, face.as_ptr());
        let old = SelectObject(canvas.hdc, font);
        SetBkMode(canvas.hdc, TRANSPARENT as i32);
        (font, old)
    };
    for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        // SAFETY: plain call on our DC.
        unsafe {
            SetTextColor(canvas.hdc, OUTLINE_COLOR);
        }
        draw_text_once(canvas, x + ox, y + oy, &letters, size, anchor);
    }
    // SAFETY: plain call on our DC.
    unsafe {
        SetTextColor(canvas.hdc, rgb(&canvas.colors.label));
    }
    draw_text_once(canvas, x, y, &letters, size, anchor);
    // SAFETY: gives the DC its old font back, then frees ours.
    unsafe {
        SelectObject(canvas.hdc, old);
        DeleteObject(font);
    }
}

fn draw_hint(canvas: &Canvas, screen: Rect) {
    draw_text(
        canvas,
        screen.w / 2,
        28,
        "press ?  for help",
        32,
        Anchor::Center,
    );
}

const HELP_LINES: [(&str, &str); 7] = [
    ("two letters", "pick a box (row, then column)"),
    ("a letter", "highlight a key in the mini keyboard"),
    ("arrows", "nudge the mini keyboard"),
    ("space", "click"),
    ("enter", "double-click"),
    ("esc", "back one step (closes at the top)"),
    ("? or /", "this help"),
];

fn draw_help(canvas: &Canvas, screen: Rect) {
    let mut lines: Vec<(String, String)> = Vec::new();
    lines.push((canvas.hotkeys.join("  "), "open / close".to_string()));
    for (keys, meaning) in HELP_LINES {
        lines.push((keys.to_string(), meaning.to_string()));
    }
    let size = 22;
    let step = size * 2;
    let w = size * 30;
    let h = step * (lines.len() as i32 + 1);
    let x = (screen.w - w) / 2;
    let y = (screen.h - h) / 2;
    draw_box(canvas, Rect { x, y, w, h }, Some(rgb(&canvas.colors.wash)));
    for (index, (keys, meaning)) in lines.iter().enumerate() {
        let line_y = y + step * (index as i32 + 1);
        draw_text(canvas, x + size * 8, line_y, keys, size, Anchor::East);
        draw_text(canvas, x + size * 9, line_y, meaning, size, Anchor::West);
    }
}

fn draw_grid(canvas: &Canvas, screen: Rect, row: Option<char>) {
    let local = Rect {
        x: 0,
        y: 0,
        w: screen.w,
        h: screen.h,
    };
    for row_letter in HOME.chars() {
        for col_letter in HOME.chars() {
            let Some(cell) = box_rect(local, row_letter, col_letter) else {
                continue;
            };
            draw_box(canvas, cell, None);
            if row.is_none() || row == Some(row_letter) {
                let x = cell.x + cell.w / 2;
                let y = cell.y + cell.h / 2;
                let label = format!("{row_letter}{col_letter}");
                draw_text(canvas, x, y, &label, cell.h / 3, Anchor::Center);
            }
        }
    }
    draw_hint(canvas, screen);
}

fn draw_keyboard(
    canvas: &Canvas,
    screen: Rect,
    key_box: Rect,
    highlighted: Option<char>,
    dx: i32,
    dy: i32,
) {
    let local = Rect {
        x: key_box.x - screen.x,
        y: key_box.y - screen.y,
        w: key_box.w,
        h: key_box.h,
    };
    draw_box(canvas, local, Some(rgb(&canvas.colors.wash)));
    for row in QWERTY_ROWS {
        for letter in row.chars() {
            let Some(key) = key_rect(local, letter, dx, dy) else {
                continue;
            };
            let fill = if highlighted == Some(letter) {
                Some(rgb(&canvas.colors.highlight))
            } else {
                None
            };
            draw_box(canvas, key, fill);
            let x = key.x + key.w / 2;
            let y = key.y + key.h / 2;
            draw_text(canvas, x, y, &letter.to_string(), key.h / 2, Anchor::Center);
        }
    }
    draw_hint(canvas, screen);
}

// Mouse

fn mouse_input(flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn click(x: i32, y: i32, count: i32) -> Option<Action> {
    // SAFETY: plain call, no pointers.
    let moved = unsafe { SetCursorPos(x, y) } != 0;
    if !moved {
        // never click where the cursor happens to be
        let detail = format!("SetCursorPos failed ({})", win_error());
        return Some(failed(FailKind::Click, detail));
    }
    let mut items: Vec<INPUT> = Vec::new();
    for _ in 0..count.max(0) {
        items.push(mouse_input(MOUSEEVENTF_LEFTDOWN));
        items.push(mouse_input(MOUSEEVENTF_LEFTUP));
    }
    // SAFETY: `items` is a valid array of INPUT of the stated size.
    let sent = unsafe {
        SendInput(
            items.len() as u32,
            items.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    } as usize;
    if sent != items.len() {
        let detail = format!(
            "SendInput sent {sent} of {} events ({})",
            items.len(),
            win_error()
        );
        return Some(failed(FailKind::Click, detail));
    }
    None
}

// Effects

/// Carry out one effect. A Win32 failure comes back as a Failed action for main to queue.
pub fn run_effect(effect: &Effect) -> Option<Action> {
    match effect {
        Effect::QueryScreen => match primary_monitor_rect() {
            Ok(screen) => push_action(Action::Opened { screen }),
            Err(failed_action) => return Some(failed_action),
        },
        Effect::SetCapture { on } => set_capture(*on),
        Effect::DrawGrid { screen, row } => {
            return draw_scene(
                *screen,
                Scene::Grid {
                    screen: *screen,
                    row: *row,
                },
            )
            .err();
        }
        Effect::DrawKeyboard {
            screen,
            key_box,
            highlighted,
            dx,
            dy,
        } => {
            return draw_scene(
                *screen,
                Scene::Keyboard {
                    screen: *screen,
                    key_box: *key_box,
                    highlighted: *highlighted,
                    dx: *dx,
                    dy: *dy,
                },
            )
            .err();
        }
        Effect::DrawHelp { screen } => {
            return draw_scene(*screen, Scene::Help { screen: *screen }).err();
        }
        Effect::Hide => hide(),
        Effect::Click { x, y, count } => {
            std::thread::sleep(Duration::from_millis(30)); // let the desktop repaint
            return click(*x, *y, *count);
        }
        Effect::Report { text } => {
            println!("zoneclicker: {text}");
            let _ = std::io::stdout().flush();
        }
        Effect::Quit => {
            // SAFETY: plain call. The message loop ends; main then runs `shutdown`.
            unsafe {
                PostQuitMessage(0);
            }
        }
    }
    None
}

/// Every exit path: stop swallowing keys, hide the overlay, remove the hook.
pub fn shutdown() {
    set_capture(false);
    hide();
    let hook = APP.with(|cell| match cell.borrow().as_ref() {
        Some(app) => app.hook,
        None => null_mut(),
    });
    if !hook.is_null() {
        // SAFETY: the handle came from SetWindowsHookExW and is removed only here.
        unsafe {
            UnhookWindowsHookEx(hook);
        }
    }
}

/// Wait for the next message. Our own wake-up is passed to main; the rest is handled here.
pub fn next_event() -> Event {
    // SAFETY: a zeroed MSG is what GetMessageW expects to fill in.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        if GetMessageW(&mut message, null_mut(), 0, 0) <= 0 {
            return Event::Quit;
        }
        if message.message == WM_APP {
            return Event::Wake;
        }
        TranslateMessage(&message);
        DispatchMessageW(&message);
        Event::Other
    }
}
