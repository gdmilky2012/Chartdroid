mod bot;
mod clickpack;

#[cfg(mobile)]
mod android_ui;

#[cfg(not(feature = "geode"))]
mod game;

#[cfg(not(feature = "geode"))]
mod hooks;

mod utils;

use bot::{Bot, BOT};
use clickpack::Button;
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::Once};

#[cfg(all(windows, not(feature = "geode")))]
use retour::static_detour;

#[cfg(windows)]
#[allow(unused_imports)]
use windows::Win32::{
    Foundation::{BOOL, HMODULE, HWND, LPARAM, LRESULT, TRUE, WPARAM},
    Graphics::Gdi::{WindowFromDC, HDC},
    System::{
        Console::FreeConsole,
        LibraryLoader::{FreeLibraryAndExitThread, GetModuleHandleA, GetProcAddress},
        SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH},
        Threading::{CreateThread, THREAD_CREATION_FLAGS},
    },
    UI::WindowsAndMessaging::{CallWindowProcA, SetWindowLongPtrA, GWLP_WNDPROC},
};

// wglSwapBuffers detour
#[cfg(all(windows, not(feature = "geode")))]
static_detour! {
    static h_wglSwapBuffers: unsafe extern "system" fn(HDC) -> i32;
}

/// wglSwapBuffers function type
#[cfg(all(windows, not(feature = "geode")))]
type FnWglSwapBuffers = unsafe extern "system" fn(HDC) -> i32;

/// returned from SetWindowLongPtrA
#[cfg(windows)]
static mut O_WNDPROC: Option<isize> = None;

/// WNDPROC hook
#[cfg(windows)]
#[no_mangle]
unsafe extern "system" fn h_wndproc(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        log::info!("CallWindowProcW hooked");
    });

    if egui_gl_hook::is_init() {
        let should_skip_wnd_proc = egui_gl_hook::on_event(umsg, wparam.0, lparam.0).unwrap();

        if should_skip_wnd_proc {
            return LRESULT(1);
        }
    }

    CallWindowProcA(
        std::mem::transmute(O_WNDPROC.unwrap()),
        hwnd,
        umsg,
        wparam,
        lparam,
    )
}

/// DLL entrypoint
///
/// # Safety
#[cfg(all(windows, not(feature = "geode")))]
#[no_mangle]
pub unsafe extern "system" fn DllMain(
    dll: *const c_void,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    match reason {
        DLL_PROCESS_ATTACH => {
            CreateThread(
                None,
                0,
                Some(zcblive_main),
                Some(dll),
                THREAD_CREATION_FLAGS(0),
                None,
            )
            .unwrap();
        }
        DLL_PROCESS_DETACH => {
            zcblive_uninitialize();
            FreeLibraryAndExitThread(std::mem::transmute::<_, HMODULE>(dll), 0);
        }
        _ => {}
    }
    TRUE
}

#[cfg(windows)]
#[no_mangle]
unsafe extern "C" fn zcblive_on_wgl_swap_buffers(hdc: HDC) {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        log::info!("wglSwapBuffers hooked");
    });

    unsafe {
        // initialize egui_gl_hook
        if !egui_gl_hook::is_init() {
            let hwnd = WindowFromDC(hdc);
            O_WNDPROC = Some(SetWindowLongPtrA(hwnd, GWLP_WNDPROC, h_wndproc as isize));
            egui_gl_hook::init(hdc).unwrap();
        }

        // paint this frame
        let _ = egui_gl_hook::paint(
            hdc,
            Box::new(|ctx| {
                BOT.draw_ui(ctx);
            }),
        )
        .map_err(|e| log::error!("paint() failed: {e}"));

        // #[cfg(not(feature = "geode"))]
        // h_wglSwapBuffers.call(hdc);
    }
}

#[cfg(all(windows, not(feature = "geode")))]
fn hk_wgl_swap_buffers(hdc: HDC) -> i32 {
    unsafe {
        if hdc == HDC(0) {
            return h_wglSwapBuffers.call(hdc);
        }
        zcblive_on_wgl_swap_buffers(hdc);
        h_wglSwapBuffers.call(hdc)
    }
}

/// Main function, first argument is unused
#[cfg(all(windows, not(feature = "geode")))]
#[no_mangle]
unsafe extern "system" fn zcblive_main(_hmod: *mut c_void) -> u32 {
    zcblive_initialize();
    1
}

// DLL externs

/// Tiny file logger for Android, logcat is hard to get at on a phone.
#[cfg(mobile)]
mod file_logger {
    use parking_lot::Mutex;
    use std::{
        io::Write,
        sync::atomic::{AtomicUsize, Ordering},
    };

    /// stop writing after this many bytes so the file can't grow forever
    const MAX_BYTES: usize = 512 * 1024;

    struct FileLogger {
        file: Mutex<Option<std::fs::File>>,
        written: AtomicUsize,
    }

    impl log::Log for FileLogger {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            if metadata.target().starts_with("zcblive") {
                metadata.level() <= log::Level::Info
            } else {
                metadata.level() <= log::Level::Warn
            }
        }

        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) || self.written.load(Ordering::Relaxed) > MAX_BYTES
            {
                return;
            }
            let line = format!(
                "[{}] {}: {}\n",
                record.level(),
                record.target(),
                record.args()
            );
            self.written.fetch_add(line.len(), Ordering::Relaxed);
            if let Some(file) = self.file.lock().as_mut() {
                let _ = file.write_all(line.as_bytes());
            }
        }

        fn flush(&self) {
            if let Some(file) = self.file.lock().as_mut() {
                let _ = file.flush();
            }
        }
    }

    pub fn init() {
        let path = crate::utils::data_dir().with_file_name("zcblive.log");
        let file = std::fs::File::create(path).ok();
        let logger = FileLogger {
            file: Mutex::new(file),
            written: AtomicUsize::new(0),
        };
        if log::set_boxed_logger(Box::new(logger)).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    }
}

/// Set after a panic in the bot. Everything is turned off from then on, so a
/// bug in the mod can never take the whole game down with it (unwinding out
/// of an `extern "C"` function aborts the process).
static BROKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs `f`, catching panics. Returns `default` if the bot is broken.
fn guard<R>(default: R, f: impl FnOnce() -> R) -> R {
    use std::sync::atomic::Ordering;
    if BROKEN.load(Ordering::Relaxed) {
        return default;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(_) => {
            BROKEN.store(true, Ordering::Relaxed);
            log::error!("ZCB Live was disabled because of a panic (see zcblive_panic.log)");
            default
        }
    }
}

static UI_SKIP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static UI_PANICS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Like `guard`, but for drawing the UI: a panic while drawing only pauses the
/// UI for a moment (about 2 seconds) and it tries again, so the menu button does
/// not disappear until the game is restarted. After 20 panics it gives up.
fn guard_ui(f: impl FnOnce()) {
    use std::sync::atomic::Ordering;
    if BROKEN.load(Ordering::Relaxed) {
        return;
    }
    let skip = UI_SKIP.load(Ordering::Relaxed);
    if skip > 0 {
        UI_SKIP.store(skip - 1, Ordering::Relaxed);
        return;
    }
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
        let n = UI_PANICS.fetch_add(1, Ordering::Relaxed) + 1;
        log::error!("panic while drawing the UI ({n}/20), see zcblive_panic.log");
        if n >= 20 {
            BROKEN.store(true, Ordering::Relaxed);
        } else {
            UI_SKIP.store(120, Ordering::Relaxed);
        }
    }
}

#[no_mangle]
unsafe extern "C" fn zcblive_initialize() {
    // wait for enter key on panics
    #[cfg(not(mobile))]
    {
        let panic_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info: &std::panic::PanicInfo<'_>| {
            panic_hook(info);
            let mut string = String::new();
            std::io::stdin().read_line(&mut string).unwrap();
            std::process::exit(1);
        }));
    }

    // there is no stdin/stdout on Android, send everything to logcat
    #[cfg(mobile)]
    {
        // everything important is written to <save dir>/zcblive.log (truncated at every start)
        file_logger::init();
        // also write panics to a file, logcat is hard to get at on a phone:
        // <Geode save dir of the mod>/zcblive_panic.log
        std::panic::set_hook(Box::new(|info| {
            use std::io::Write;
            let msg = format!("panic: {info}\n");
            log::error!("{msg}");
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(utils::data_dir().with_file_name("zcblive_panic.log"))
                .and_then(|mut f| f.write_all(msg.as_bytes()));
        }));
    }

    #[cfg(not(feature = "geode"))]
    BOT.maybe_alloc_console();

    #[cfg(all(feature = "geode", not(mobile)))]
    let _ = simple_logger::SimpleLogger::new().init();

    #[cfg(all(windows, not(feature = "geode")))]
    init_gl_hook();

    // init bot
    guard((), || BOT.init());
}

#[cfg(all(windows, not(feature = "geode")))]
unsafe fn init_gl_hook() {
    // get swapbuffers function (yes, opengl32.dll is also the 64-bit one)
    let opengl = GetModuleHandleA(windows::core::s!("OPENGL32.dll")).unwrap();
    let swap_buffers: FnWglSwapBuffers =
        std::mem::transmute(GetProcAddress(opengl, windows::core::s!("wglSwapBuffers")));

    log::info!("wglSwapBuffers: {:#X}", swap_buffers as usize);

    // initialize swapbuffers hook
    if let Ok(detour) = h_wglSwapBuffers
        .initialize(swap_buffers, hk_wgl_swap_buffers)
        .map_err(|e| log::error!("failed to initialize wglSwapBuffers: {e}"))
    {
        detour.enable().unwrap();
    }
}

#[no_mangle]
unsafe extern "C" fn zcblive_uninitialize() {
    guard((), || {
        log::info!("saving config & env before detach...");
        BOT.conf.save();
        BOT.env.save();

        #[cfg(all(windows, not(feature = "geode")))]
        let _ = hooks::disable_hooks().map_err(|e| log::error!("failed to disable hooks: {e}"));

        #[cfg(all(windows, not(feature = "geode")))]
        if h_wglSwapBuffers
            .disable()
            .map_err(|e| log::error!("failed to disable wglSwapBuffers: {e}"))
            .is_ok()
            && BOT.conf.show_console
        {
            let _ = FreeConsole().map_err(|e| log::error!("FreeConsole failed: {e}"));
        }

        // On Android the sounds belong to the game's FMOD system, which may already
        // be gone while the process exits: don't touch it, just leave.
        #[cfg(not(mobile))]
        {
            BOT = Lazy::new(Box::<Bot>::default);
        }
    })
}

#[no_mangle]
unsafe extern "C" fn zcblive_on_action(button: u8, player2: bool, push: bool) {
    // newer game versions have more button values than jump/left/right (the
    // platformer pause sends value 5, for example): ignore them instead of
    // panicking, a panic disables the whole mod until the game is restarted
    if !(1..=3).contains(&button) {
        return;
    }
    guard((), || BOT.on_action(Button::from_u8(button), player2, push));
}

/// optional implementation
#[no_mangle]
unsafe extern "C" fn zcblive_on_reset() {
    guard((), || BOT.on_reset());
}

#[no_mangle]
unsafe extern "C" fn zcblive_set_is_in_level(is_in_level: bool) {
    guard((), || BOT.is_in_level = is_in_level);
}

/// optional implementation
#[no_mangle]
unsafe extern "C" fn zcblive_set_playlayer_time(playlayer_time: f64) {
    guard((), || BOT.playlayer_time = playlayer_time);
}

/// can pass NULL to `playlayer`
#[no_mangle]
unsafe extern "C" fn zcblive_on_init(playlayer: usize) {
    guard((), || BOT.on_init(playlayer));
}

/// equivalent to passing NULL to `zcblive_on_init`. optional implementation
#[no_mangle]
unsafe extern "C" fn zcblive_on_quit() {
    guard((), || BOT.on_exit());
}

/// optional implementation
#[no_mangle]
unsafe extern "C" fn zcblive_on_death() {
    guard((), || BOT.on_death());
}

#[no_mangle]
unsafe extern "C" fn zcblive_do_force_player2_sounds() -> bool {
    guard(false, || BOT.conf.force_player2_sounds)
}

#[no_mangle]
unsafe extern "C" fn zcblive_do_use_alternate_hook() -> bool {
    guard(false, || BOT.conf.use_alternate_hook)
}

/// required for release buttons on death
#[no_mangle]
unsafe extern "C" fn zcblive_on_update(dt: f32) {
    guard((), || BOT.on_update(dt));
}

/// Phone: whether the UI should also be shown while playing a level.
#[no_mangle]
unsafe extern "C" fn zcblive_show_ui_in_level() -> bool {
    guard(false, || BOT.conf.show_ui_in_level)
}

/// Keybind from the mod settings: 0 = toggle menu, 1 = toggle clickbot, 2 = toggle noise.
#[no_mangle]
unsafe extern "C" fn zcblive_toggle(which: u8) {
    guard((), || BOT.toggle_from_key(which));
}

#[repr(C)]
pub struct FMODFns {
    extra_driver_data: fn() -> *mut c_void,
}

impl Default for FMODFns {
    fn default() -> Self {
        Self {
            extra_driver_data: unsafe { std::mem::transmute(std::ptr::null_mut() as *mut c_void) },
        }
    }
}

/// required
#[no_mangle]
unsafe extern "C" fn zcblive_set_fmod_callbacks(fmod_fns: FMODFns) {
    //BOT.fmod_fns = fmod_fns;
}

// ---------------------------------------------------------------------------
// Android entry points (called from src/main.cpp)
// ---------------------------------------------------------------------------

/// Sets the base folder where ZCB Live keeps its `.zcb` directory (config,
/// env, clickpacks). Must be called before `zcblive_initialize`.
///
/// On Android the working directory is `/` (read-only), so the process working
/// directory is moved to `path` as well; this also makes the relative `.zcb`
/// paths used by ClickpackDB end up in the right place.
#[no_mangle]
unsafe extern "C" fn zcblive_set_data_dir(path: *const std::ffi::c_char) {
    if path.is_null() {
        return;
    }
    let base = std::path::PathBuf::from(std::ffi::CStr::from_ptr(path).to_string_lossy().to_string());
    let _ = std::fs::create_dir_all(&base);
    #[cfg(mobile)]
    let _ = std::env::set_current_dir(&base)
        .map_err(|e| log::error!("failed to set working directory to {base:?}: {e}"));
    utils::set_data_dir(base.join(".zcb"));
}

#[cfg(mobile)]
mod android_entry {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Whether the menu button / menu may be shown right now (set by C++ every
    /// frame: hidden while playing or in the editor, shown when paused).
    static UI_VISIBLE: AtomicBool = AtomicBool::new(false);
    static WAS_VISIBLE: AtomicBool = AtomicBool::new(false);
    static GL_INIT_FAILED: AtomicBool = AtomicBool::new(false);
    /// short status text for the on-screen diagnostics of the iOS build
    static STATUS: parking_lot::Mutex<String> = parking_lot::Mutex::new(String::new());
    static PAINTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static PAINT_ERRS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// Writes a NUL terminated one line status into `buf`.
    #[no_mangle]
    unsafe extern "C" fn zcblive_status(buf: *mut std::ffi::c_char, cap: usize) {
        if buf.is_null() || cap == 0 {
            return;
        }
        let msg = format!(
            "gl={} paints={} errs={} {}",
            if egui_gl_hook::is_init() { "ok" } else if GL_INIT_FAILED.load(Ordering::Relaxed) { "FAILED" } else { "wait" },
            PAINTS.load(Ordering::Relaxed),
            PAINT_ERRS.load(Ordering::Relaxed),
            STATUS.lock()
        );
        let bytes = msg.as_bytes();
        let n = bytes.len().min(cap - 1);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
    }

    #[no_mangle]
    unsafe extern "C" fn zcblive_android_set_ui_visible(visible: bool) {
        UI_VISIBLE.store(visible, Ordering::Relaxed);
    }

    /// Draws the UI. Call on the GL thread after the game finished drawing the frame.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_render(width: u32, height: u32) {
        if !UI_VISIBLE.load(Ordering::Relaxed) {
            if WAS_VISIBLE.swap(false, Ordering::Relaxed) && egui_gl_hook::is_init() {
                egui_gl_hook::reset_input();
            }
            return;
        }
        WAS_VISIBLE.store(true, Ordering::Relaxed);

        if !egui_gl_hook::is_init() {
            if GL_INIT_FAILED.load(Ordering::Relaxed) {
                return;
            }
            if let Err(e) = egui_gl_hook::init() {
                log::error!("failed to initialize egui: {e}");
                *STATUS.lock() = format!("init: {e}");
                GL_INIT_FAILED.store(true, Ordering::Relaxed);
                return;
            }
            log::info!("egui initialized ({width}x{height})");
        }

        guard_ui(|| {
            let _ = egui_gl_hook::paint(
                width,
                height,
                Box::new(|ctx| {
                    BOT.draw_ui(ctx);
                }),
            )
            .map(|_| {
                PAINTS.fetch_add(1, Ordering::Relaxed);
            })
            .map_err(|e| {
                log::error!("paint() failed: {e}");
                PAINT_ERRS.fetch_add(1, Ordering::Relaxed);
                *STATUS.lock() = format!("paint: {e}");
            });
        });
    }

    /// `phase`: 0 began, 1 moved, 2 ended, 3 cancelled. Coordinates are in
    /// pixels with the origin at the top left. Returns true if the touch was
    /// consumed by the UI and must not reach the game.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_touch(phase: i32, id: i32, x: f32, y: f32) -> bool {
        if !UI_VISIBLE.load(Ordering::Relaxed) {
            return false;
        }
        egui_gl_hook::on_touch(phase, id, x, y)
    }

    /// True while a text field of the UI has focus: the soft keyboard should be
    /// open and typed text must go to the UI instead of the game.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_wants_keyboard() -> bool {
        UI_VISIBLE.load(Ordering::Relaxed) && egui_gl_hook::wants_keyboard()
    }

    #[no_mangle]
    unsafe extern "C" fn zcblive_android_focus_serial() -> u32 {
        egui_gl_hook::focus_serial()
    }

    /// Text of the focused text field of the UI (NUL terminated, valid until the
    /// next UI run). The phone keyboard is filled with it when it opens.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_content_text() -> *const std::ffi::c_char {
        egui_gl_hook::focused_text_ptr()
    }

    /// UTF-8, NUL terminated text typed on the soft keyboard ("\n" = enter).
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_text(text: *const std::ffi::c_char) {
        if text.is_null() {
            return;
        }
        let text = std::ffi::CStr::from_ptr(text).to_string_lossy();
        egui_gl_hook::push_text(&text);
    }

    #[no_mangle]
    unsafe extern "C" fn zcblive_android_backspace() {
        egui_gl_hook::push_backspace();
    }

    /// Gives the mod the game's `FMOD::System*` so it does not have to create a
    /// second FMOD system of its own.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_set_fmod_system(system: *mut c_void) {
        guard((), || BOT.attach_game_fmod(system as *mut gfmod::FMOD_SYSTEM));
    }

    /// Called when the game's FMOD system could not be found for a long time.
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_fmod_fallback() {
        guard((), || BOT.fallback_own_fmod());
    }

    /// Copies the pending url egui wants to open into `buf` (NUL terminated).
    #[no_mangle]
    unsafe extern "C" fn zcblive_android_take_open_url(
        buf: *mut std::ffi::c_char,
        cap: usize,
    ) -> bool {
        let Some(url) = egui_gl_hook::take_open_url() else {
            return false;
        };
        if buf.is_null() || url.len() + 1 > cap {
            return false;
        }
        std::ptr::copy_nonoverlapping(url.as_ptr(), buf as *mut u8, url.len());
        *buf.add(url.len()) = 0;
        true
    }
}
