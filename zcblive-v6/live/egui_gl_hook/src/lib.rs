//! Platform backends for drawing egui on top of Geometry Dash.
//!
//! * Windows: hooks `wglSwapBuffers` and the window procedure (see `win.rs`).
//! * Android: draws from `CCDirector::drawScene` on the GL thread and receives
//!   touches forwarded by the C++ side (see `android.rs`).
#![allow(static_mut_refs)]

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(any(target_os = "android", target_os = "ios"))]
mod android;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use android::*;
