//! Android backend: egui is painted from the game's GL thread (the C++ side
//! calls into us at the end of `CCDirector::drawScene`) and input comes from
//! the touches forwarded by the C++ side (`CCTouchDispatcher::touches`).
//!
//! Everything here must be called from the GL thread.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::{
    collections::HashSet,
    ffi::{c_void, CStr},
    sync::Arc,
    time::{Duration, Instant},
};

/// Same values as cocos2d's `CCTOUCHBEGAN` .. `CCTOUCHCANCELLED`.
pub const TOUCH_BEGAN: i32 = 0;
pub const TOUCH_MOVED: i32 = 1;
pub const TOUCH_ENDED: i32 = 2;
pub const TOUCH_CANCELLED: i32 = 3;

/// The UI is laid out as if the screen was this many points tall (before the
/// user's own UI scale is applied), so that text is readable on phones.
const REFERENCE_HEIGHT_POINTS: f32 = 450.0;

struct TouchEvent {
    phase: i32,
    x: f32,
    y: f32,
}

struct EguiState {
    egui_ctx: egui::Context,
    painter: egui_glow::Painter,
    touches: Vec<TouchEvent>,
    /// touch that is currently driving the egui pointer
    primary_touch: Option<i32>,
    /// touches that started on top of egui, these never reach the game
    owned_touches: HashSet<i32>,
    start: Instant,
    screen_px: (u32, u32),
    open_url: Option<String>,
    /// text / key events coming from the soft keyboard
    keyboard_events: Vec<Event>,
    /// true while a text field has focus (updated after every UI run)
    wants_keyboard: bool,
    /// result of the last UI run, painted again on frames where the UI did not
    /// need to be re-run (saves a lot of CPU when nothing changes)
    cached: Vec<egui::ClippedPrimitive>,
    cached_pixels_per_point: f32,
    has_cached: bool,
    /// when the UI has to be run again even without input (`None` = never)
    run_at: Option<Instant>,
    last_size: (u32, u32),
    /// text of the focused text field (NUL terminated), the C++ side hands it
    /// to the phone keyboard when it opens, so that Backspace works on text
    /// that was typed earlier
    focused_text: std::ffi::CString,
}

static mut STATE: Option<EguiState> = None;

/// Areas (in egui points) that belong to the UI this frame: touches that start
/// inside of them are consumed, everything else goes to the game.
static mut BLOCK_RECTS: Vec<Rect> = Vec::new();

static LAST_FOCUSED_ID: std::sync::Mutex<Option<egui::Id>> = std::sync::Mutex::new(None);
static FOCUS_SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Changes every time another text field gets the focus: the phone keyboard
/// has to be reopened then so it learns the text of the new field.
pub fn focus_serial() -> u32 {
    FOCUS_SERIAL.load(std::sync::atomic::Ordering::Relaxed)
}

static TEXT_OVERRIDE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A text field that knows its own text reports it here while it has focus, so
/// the phone keyboard always knows the real text (Backspace needs that).
pub fn set_focused_text(text: &str) {
    if let Ok(mut o) = TEXT_OVERRIDE.lock() {
        *o = Some(text.to_string());
    }
}

/// Call at the start of every UI frame.
pub fn clear_block_rects() {
    unsafe { BLOCK_RECTS.clear() }
}

/// Registers an area that must swallow touches (windows, the menu button).
pub fn add_block_rect(rect: Rect) {
    unsafe { BLOCK_RECTS.push(rect) }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("state was not initialized")]
    NotInit,
    #[error("state was already initialized")]
    AlreadyInit,
    #[error("could not create painter: `{0}`")]
    PainterError(#[from] egui_glow::PainterError),
}

pub fn is_init() -> bool {
    unsafe { &STATE }.is_some()
}

/// Kept for API compatibility with the Windows backend. Touch positions are
/// converted when the frame starts, so there is nothing to do here.
pub fn set_changing_scale(_is_changing_scale: bool, _prev_scale: f32) {}

/// Extra scale applied on top of the user's UI scale.
pub fn platform_scale() -> f32 {
    let (_, h) = unsafe { &STATE }.as_ref().map(|s| s.screen_px).unwrap_or((0, 0));
    if h == 0 {
        return 1.0;
    }
    (h as f32 / REFERENCE_HEIGHT_POINTS).clamp(1.0, 6.0)
}

pub fn get_screen_size() -> Result<(u32, u32), Error> {
    unsafe { &STATE }
        .as_ref()
        .map(|s| s.screen_px)
        .ok_or(Error::NotInit)
}

/// Resolves GL functions on iOS: the OpenGLES framework is already loaded by
/// the game, every GL function is a normal exported symbol of it.
#[cfg(target_os = "ios")]
unsafe fn make_gl_loader() -> impl FnMut(&CStr) -> *const c_void {
    let gles = libc::dlopen(
        c"/System/Library/Frameworks/OpenGLES.framework/OpenGLES".as_ptr(),
        libc::RTLD_NOW,
    );
    move |name: &CStr| unsafe {
        let mut p = if gles.is_null() {
            std::ptr::null_mut()
        } else {
            libc::dlsym(gles, name.as_ptr())
        };
        if p.is_null() {
            p = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        }
        p as *const c_void
    }
}

/// Resolves GL functions. `libGLESv2.so` / `libEGL.so` are already loaded by
/// the game, `dlopen` just gives us a handle to them.
#[cfg(target_os = "android")]
unsafe fn make_gl_loader() -> impl FnMut(&CStr) -> *const c_void {
    let gles = libc::dlopen(c"libGLESv2.so".as_ptr(), libc::RTLD_NOW);
    let egl = libc::dlopen(c"libEGL.so".as_ptr(), libc::RTLD_NOW);

    type EglGetProcAddress = unsafe extern "C" fn(*const libc::c_char) -> *const c_void;
    let egl_get_proc_address: Option<EglGetProcAddress> = if egl.is_null() {
        None
    } else {
        let f = libc::dlsym(egl, c"eglGetProcAddress".as_ptr());
        if f.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, EglGetProcAddress>(f))
        }
    };

    move |name: &CStr| unsafe {
        if !gles.is_null() {
            let p = libc::dlsym(gles, name.as_ptr());
            if !p.is_null() {
                return p as *const c_void;
            }
        }
        match egl_get_proc_address {
            Some(f) => f(name.as_ptr()),
            None => std::ptr::null(),
        }
    }
}

/// Must be called on the GL thread with the game's GL context current.
pub unsafe fn init() -> Result<(), Error> {
    if is_init() {
        return Err(Error::AlreadyInit);
    }

    let gl = Arc::new(egui_glow::glow::Context::from_loader_function_cstr(
        make_gl_loader(),
    ));
    // the game's own GL context is used as is, no need to create another one
    let painter = egui_glow::Painter::new(gl, "", None)?;

    STATE = Some(EguiState {
        egui_ctx: {
            let ctx = egui::Context::default();
            // dragging on a label must scroll, not select text (there is no copy/paste here)
            ctx.style_mut(|s| s.interaction.selectable_labels = false);
            ctx
        },
        painter,
        touches: Vec::new(),
        primary_touch: None,
        owned_touches: HashSet::new(),
        start: Instant::now(),
        screen_px: (0, 0),
        open_url: None,
        keyboard_events: Vec::new(),
        wants_keyboard: false,
        cached: Vec::new(),
        cached_pixels_per_point: 1.0,
        has_cached: false,
        run_at: None,
        last_size: (0, 0),
        focused_text: std::ffi::CString::default(),
    });
    Ok(())
}

pub fn destroy() -> Result<(), Error> {
    let state = unsafe { STATE.as_mut() }.ok_or(Error::NotInit)?;
    state.painter.destroy();
    Ok(())
}

/// Drops pending input, call when the UI gets hidden so that no touch stays
/// "stuck" inside egui.
pub fn reset_input() {
    if let Some(state) = unsafe { STATE.as_mut() } {
        state.touches.clear();
        state.primary_touch = None;
        state.owned_touches.clear();
        state.keyboard_events.clear();
        state.wants_keyboard = false;
        state.has_cached = false; // run the UI again as soon as it is shown
        unsafe { BLOCK_RECTS.clear() };
    }
}

/// True while a text field of the UI has focus, i.e. the soft keyboard should
/// be open and typed text should go to the UI.
pub fn wants_keyboard() -> bool {
    unsafe { &STATE }
        .as_ref()
        .map(|s| s.wants_keyboard)
        .unwrap_or(false)
}

/// Text currently inside of the focused text field (NUL terminated, valid until
/// the next UI run). Empty when nothing is focused or it could not be found.
pub fn focused_text_ptr() -> *const std::ffi::c_char {
    match unsafe { STATE.as_ref() } {
        Some(s) => s.focused_text.as_ptr(),
        None => c"".as_ptr(),
    }
}

/// Finds the text of the focused text field: it is the text painted inside of
/// the rectangle egui reported for the IME. Placeholder (hint) text is skipped.
fn find_focused_text(
    ctx: &egui::Context,
    shapes: &[egui::epaint::ClippedShape],
    ime_rect: Rect,
    cursor_rect: Rect,
) -> String {
    let weak = ctx.style().visuals.weak_text_color();
    let normal = ctx.style().visuals.text_color();
    let area = ime_rect.expand(2.0);
    for clipped in shapes {
        if let egui::epaint::Shape::Text(t) = &clipped.shape {
            let bounds = egui::epaint::Shape::Text(t.clone()).visual_bounding_rect();
            if !area.intersects(bounds) {
                continue;
            }
            // placeholder text: painted in a dimmer colour than normal text, or
            // (when the field is empty) the cursor sits at the very start of it
            let dim = |c: egui::Color32| c != egui::Color32::PLACEHOLDER && c != normal;
            let is_hint = t.override_text_color == Some(weak)
                || t.override_text_color.map_or(false, dim)
                || t.galley
                    .job
                    .sections
                    .first()
                    .map_or(false, |sec| sec.format.color == weak || dim(sec.format.color))
                || ((cursor_rect.min.x - bounds.min.x).abs() < 3.0 && bounds.width() > 12.0);
            if is_hint {
                continue;
            }
            return t.galley.text().to_string();
        }
    }
    String::new()
}

/// Text typed on the soft keyboard. A `\n` is the "done"/enter key.
pub fn push_text(text: &str) {
    let Some(state) = (unsafe { STATE.as_mut() }) else {
        return;
    };
    let mut buf = String::new();
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            if !buf.is_empty() {
                state.keyboard_events.push(Event::Text(std::mem::take(&mut buf)));
            }
            push_key_events(&mut state.keyboard_events, Key::Enter);
        } else if !ch.is_control() {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        state.keyboard_events.push(Event::Text(buf));
    }
}

/// Backspace key of the soft keyboard.
pub fn push_backspace() {
    if let Some(state) = unsafe { STATE.as_mut() } {
        push_key_events(&mut state.keyboard_events, Key::Backspace);
    }
}

/// Enter key (used by the on-screen keyboard helper bar).
pub fn push_enter() {
    if let Some(state) = unsafe { STATE.as_mut() } {
        push_key_events(&mut state.keyboard_events, Key::Enter);
    }
}

/// Deletes the whole text of the focused text field (many backspaces, this
/// works no matter what the soft keyboard thinks the text is).
pub fn push_clear_text() {
    if let Some(state) = unsafe { STATE.as_mut() } {
        for _ in 0..80 {
            push_key_events(&mut state.keyboard_events, Key::Backspace);
        }
    }
}

fn push_key_events(events: &mut Vec<Event>, key: Key) {
    for pressed in [true, false] {
        events.push(Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
}

/// Takes the url egui wanted to open (e.g. the Discord link), if any.
pub fn take_open_url() -> Option<String> {
    unsafe { STATE.as_mut() }.and_then(|s| s.open_url.take())
}

/// Returns `true` if this touch belongs to egui and must NOT be passed to the
/// game. Coordinates are in physical pixels, origin at the top left corner.
pub fn on_touch(phase: i32, id: i32, x: f32, y: f32) -> bool {
    let Some(state) = (unsafe { STATE.as_mut() }) else {
        return false;
    };

    let zoom = state.egui_ctx.zoom_factor().max(0.01);
    let consumed = match phase {
        TOUCH_BEGAN => {
            let pos = Pos2::new(x / zoom, y / zoom);
            let in_rect = unsafe { BLOCK_RECTS.iter() }.any(|r| r.expand(6.0).contains(pos));
            // also covers combo box popups, dialogs and anything else egui draws
            let in_layer = state
                .egui_ctx
                .layer_id_at(pos)
                .map_or(false, |l| l.order != egui::Order::Background);
            let over_egui = in_rect || in_layer;
            if over_egui {
                state.owned_touches.insert(id);
            }
            if state.primary_touch.is_none() {
                state.primary_touch = Some(id);
            }
            over_egui
        }
        TOUCH_MOVED => state.owned_touches.contains(&id),
        _ => state.owned_touches.remove(&id),
    };

    // only one finger drives the egui pointer
    if state.primary_touch == Some(id) {
        state.touches.push(TouchEvent { phase, x, y });
        if phase == TOUCH_ENDED || phase == TOUCH_CANCELLED {
            state.primary_touch = None;
        }
    }
    consumed
}

/// Runs `run_fn` (only when needed) and paints the result over the current
/// framebuffer. `width`/`height` are the size of the framebuffer in pixels.
pub unsafe fn paint(
    width: u32,
    height: u32,
    run_fn: Box<dyn Fn(&egui::Context)>,
) -> Result<(), Error> {
    let state = STATE.as_mut().ok_or(Error::NotInit)?;
    state.screen_px = (width, height);

    // The UI only has to be run again when there is input, when the screen
    // size changed, or when egui asked for a repaint (animations, timers).
    // On every other frame the previous result is simply painted again.
    let now = Instant::now();
    let has_input = !state.touches.is_empty() || !state.keyboard_events.is_empty();
    let size_changed = state.last_size != (width, height);
    let timer_due = matches!(state.run_at, Some(t) if now >= t);
    let must_run = !state.has_cached || has_input || size_changed || timer_due;

    if must_run {
        state.last_size = (width, height);

        let zoom = state.egui_ctx.zoom_factor().max(0.01);
        let mut events = Vec::with_capacity(state.touches.len() * 2 + state.keyboard_events.len());
        for t in state.touches.drain(..) {
            let pos = Pos2::new(t.x / zoom, t.y / zoom);
            events.push(Event::PointerMoved(pos));
            if t.phase == TOUCH_BEGAN || t.phase == TOUCH_ENDED || t.phase == TOUCH_CANCELLED {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: t.phase == TOUCH_BEGAN,
                    modifiers: Modifiers::NONE,
                });
            }
            if t.phase == TOUCH_ENDED || t.phase == TOUCH_CANCELLED {
                events.push(Event::PointerGone);
            }
        }
        events.append(&mut state.keyboard_events);

        let raw_input = RawInput {
            modifiers: Modifiers::NONE,
            events,
            screen_rect: Some(Rect {
                min: Pos2::ZERO,
                max: Pos2::new(width as f32 / zoom, height as f32 / zoom),
            }),
            time: Some(state.start.elapsed().as_secs_f64()),
            max_texture_side: None,
            predicted_dt: 1.0 / 60.0,
            hovered_files: vec![],
            dropped_files: vec![],
            focused: true,
            ..Default::default()
        };

        let egui::FullOutput {
            platform_output,
            mut textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = state.egui_ctx.run(raw_input, &*run_fn);

        if let Some(open_url) = platform_output.open_url {
            state.open_url = Some(open_url.url);
        }

        for (id, image_delta) in textures_delta.set {
            state.painter.set_texture(id, &image_delta);
        }

        // remember the text of the focused field (see `focused_text_ptr`)
        if state.egui_ctx.wants_keyboard_input() {
            let known = TEXT_OVERRIDE.lock().ok().and_then(|mut o| o.take());
            let text = match (known, platform_output.ime) {
                (Some(t), _) => t,
                (None, Some(ime)) => {
                    find_focused_text(&state.egui_ctx, &shapes, ime.rect, ime.cursor_rect)
                }
                (None, None) => String::new(),
            };
            state.focused_text = std::ffi::CString::new(text.replace('\0', "")).unwrap_or_default();
        }

        state.cached = state.egui_ctx.tessellate(shapes, pixels_per_point);
        state.cached_pixels_per_point = pixels_per_point;
        state.has_cached = true;
        state.wants_keyboard = state.egui_ctx.wants_keyboard_input();
        if state.wants_keyboard {
            let focused = state.egui_ctx.memory(|m| m.focused());
            if let Ok(mut last) = LAST_FOCUSED_ID.lock() {
                if *last != focused {
                    *last = focused;
                    FOCUS_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }

        // when does egui want to run again?
        let delay = viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);
        state.run_at = Instant::now().checked_add(delay);

        for id in textures_delta.free.drain(..) {
            state.painter.free_texture(id);
        }
    }

    state.painter.paint_primitives(
        [width, height],
        state.cached_pixels_per_point,
        &state.cached,
    );
    Ok(())
}
