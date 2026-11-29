//! Android-only UI pieces: the floating, semi-transparent ZCB button that
//! opens/closes the menu.

use egui::{pos2, vec2, Color32, ColorImage, Context, Id, Order, Rect, Sense, TextureOptions};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

/// 128x128 RGBA, the square (rounded corners) ZCB logo, shown in full.
const ICON_SIZE: usize = 128;
const ICON_RGBA: &[u8] = include_bytes!("../assets/button.rgba");

/// Size of the button in points.
const BUTTON_SIZE: f32 = 38.0;
/// Opacity while the button is not being touched (0..=255).
const IDLE_ALPHA: u8 = 105;

static ICON: Lazy<Mutex<Option<egui::TextureHandle>>> = Lazy::new(|| Mutex::new(None));

/// Draws the floating button. It is faded while idle and fully opaque while
/// it is pressed. It can be dragged around, `pos` keeps the position.
///
/// Returns `true` when the button was tapped.
pub fn show_menu_button(ctx: &Context, pos: &mut Option<[f32; 2]>) -> bool {
    let screen = ctx.screen_rect();
    let current = pos
        .map(|p| pos2(p[0], p[1]))
        .unwrap_or_else(|| pos2(10.0, screen.height() * 0.4));

    // keep it on screen (the screen size changes with the UI scale)
    let current = pos2(
        current.x.clamp(0.0, (screen.width() - BUTTON_SIZE).max(0.0)),
        current
            .y
            .clamp(0.0, (screen.height() - BUTTON_SIZE).max(0.0)),
    );

    let texture_id = {
        let mut icon = ICON.lock();
        icon.get_or_insert_with(|| {
            ctx.load_texture(
                "zcb_menu_button",
                ColorImage::from_rgba_unmultiplied([ICON_SIZE, ICON_SIZE], ICON_RGBA),
                TextureOptions::LINEAR,
            )
        })
        .id()
    };

    let mut tapped = false;
    let mut new_pos = current;
    egui::Area::new(Id::new("zcb_menu_button"))
        .order(Order::Foreground)
        .fixed_pos(current)
        .show(ctx, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(BUTTON_SIZE, BUTTON_SIZE), Sense::click_and_drag());

            egui_gl_hook::add_block_rect(rect);

            let alpha = if response.is_pointer_button_down_on() {
                255
            } else {
                IDLE_ALPHA
            };
            ui.painter().image(
                texture_id,
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::from_white_alpha(alpha),
            );

            if response.dragged() {
                new_pos += response.drag_delta();
            }
            if response.clicked() {
                tapped = true;
            }
        });

    if new_pos != current || pos.is_none() {
        *pos = Some([new_pos.x, new_pos.y]);
    }
    tapped
}

