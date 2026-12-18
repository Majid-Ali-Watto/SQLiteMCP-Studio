//! Colors and the egui style: dark, zinc greys with sky / emerald / amber accents.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const ZINC_950: Color32 = Color32::from_rgb(0x09, 0x09, 0x0b);
pub const ZINC_900: Color32 = Color32::from_rgb(0x18, 0x18, 0x1b);
pub const ZINC_800: Color32 = Color32::from_rgb(0x27, 0x27, 0x2a);
pub const ZINC_700: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x46);
pub const ZINC_600: Color32 = Color32::from_rgb(0x52, 0x52, 0x5b);
pub const ZINC_500: Color32 = Color32::from_rgb(0x71, 0x71, 0x7a);
pub const ZINC_400: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xaa);
pub const ZINC_300: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd8);
pub const ZINC_200: Color32 = Color32::from_rgb(0xe4, 0xe4, 0xe7);
pub const ZINC_100: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf5);

pub const SKY_600: Color32 = Color32::from_rgb(0x02, 0x84, 0xc7);
pub const SKY_500: Color32 = Color32::from_rgb(0x0e, 0xa5, 0xe9);
pub const SKY_400: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
pub const SKY_300: Color32 = Color32::from_rgb(0x7d, 0xd3, 0xfc);
pub const SKY_200: Color32 = Color32::from_rgb(0xba, 0xe6, 0xfd);
pub const SKY_100: Color32 = Color32::from_rgb(0xe0, 0xf2, 0xfe);
/// sky-900 at 40% over the dark background: selected rows in lists.
pub const SKY_SELECTED: Color32 = Color32::from_rgb(0x0a, 0x26, 0x34);
/// sky-900 at 60%: the selected grid cell.
pub const SKY_CELL: Color32 = Color32::from_rgb(0x0b, 0x31, 0x45);
pub const SKY_DROP: Color32 = Color32::from_rgb(0x08, 0x1d, 0x2b);

pub const EMERALD_600: Color32 = Color32::from_rgb(0x05, 0x96, 0x69);
pub const EMERALD_400: Color32 = Color32::from_rgb(0x34, 0xd3, 0x99);
pub const EMERALD_300: Color32 = Color32::from_rgb(0x6e, 0xe7, 0xb7);
pub const EMERALD_800: Color32 = Color32::from_rgb(0x06, 0x5f, 0x46);
pub const EMERALD_950: Color32 = Color32::from_rgb(0x02, 0x2c, 0x22);
pub const EMERALD_700: Color32 = Color32::from_rgb(0x04, 0x78, 0x57);

pub const AMBER_600: Color32 = Color32::from_rgb(0xd9, 0x77, 0x06);
pub const AMBER_500: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);
pub const AMBER_400: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24);
pub const AMBER_300: Color32 = Color32::from_rgb(0xfc, 0xd3, 0x4d);
pub const AMBER_200: Color32 = Color32::from_rgb(0xfd, 0xe6, 0x8a);
pub const AMBER_700: Color32 = Color32::from_rgb(0xb4, 0x53, 0x09);
pub const AMBER_800: Color32 = Color32::from_rgb(0x92, 0x40, 0x0e);
pub const AMBER_950: Color32 = Color32::from_rgb(0x45, 0x1a, 0x03);

pub const RED_400: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
pub const RED_500: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const RED_200: Color32 = Color32::from_rgb(0xfe, 0xca, 0xca);
pub const RED_700: Color32 = Color32::from_rgb(0xb9, 0x1c, 0x1c);
pub const RED_800: Color32 = Color32::from_rgb(0x99, 0x1b, 0x1b);
pub const RED_950: Color32 = Color32::from_rgb(0x45, 0x0a, 0x0a);

pub const VIOLET_400: Color32 = Color32::from_rgb(0xa7, 0x8b, 0xfa);
pub const FUCHSIA_400: Color32 = Color32::from_rgb(0xe8, 0x79, 0xf9);

/// Body text size, and the small size used for hints, badges and the status bar.
pub const TEXT: f32 = 14.0;
pub const SMALL: f32 = 12.0;
pub const MONO: f32 = 12.0;

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn small() -> FontId {
    FontId::proportional(SMALL)
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(16.0)),
            (TextStyle::Body, FontId::proportional(TEXT)),
            (TextStyle::Button, FontId::proportional(TEXT)),
            (TextStyle::Small, FontId::proportional(SMALL)),
            (TextStyle::Monospace, mono(MONO)),
        ]
        .into();
        // Labels are plain text; only the cell inspector opts into selection.
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.scroll.floating = true;
        style.spacing.scroll.bar_width = 8.0;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = ZINC_900;
        v.window_fill = ZINC_900;
        v.extreme_bg_color = ZINC_950;
        v.faint_bg_color = ZINC_900;
        v.override_text_color = None;
        v.hyperlink_color = SKY_400;
        v.selection.bg_fill = SKY_600.linear_multiply(0.6);
        v.selection.stroke = Stroke::new(1.0, SKY_100);
        v.window_stroke = Stroke::new(1.0, ZINC_700);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(6);
        v.text_cursor.stroke = Stroke::new(2.0, SKY_400);

        let r = CornerRadius::same(4);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = ZINC_900;
        w.noninteractive.weak_bg_fill = ZINC_900;
        w.noninteractive.bg_stroke = Stroke::new(1.0, ZINC_800);
        w.noninteractive.fg_stroke = Stroke::new(1.0, ZINC_200);
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = ZINC_950;
        w.inactive.weak_bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_stroke = Stroke::new(1.0, ZINC_700);
        w.inactive.fg_stroke = Stroke::new(1.0, ZINC_200);
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = ZINC_800;
        w.hovered.weak_bg_fill = ZINC_800;
        w.hovered.bg_stroke = Stroke::new(1.0, ZINC_700);
        w.hovered.fg_stroke = Stroke::new(1.0, ZINC_100);
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = ZINC_700;
        w.active.weak_bg_fill = ZINC_700;
        w.active.bg_stroke = Stroke::new(1.0, SKY_500);
        w.active.fg_stroke = Stroke::new(1.0, ZINC_100);
        w.active.corner_radius = r;
        w.active.expansion = 0.0;
        w.open.bg_fill = ZINC_800;
        w.open.weak_bg_fill = ZINC_800;
        w.open.bg_stroke = Stroke::new(1.0, ZINC_700);
        w.open.fg_stroke = Stroke::new(1.0, ZINC_100);
        w.open.corner_radius = r;
    });
}
