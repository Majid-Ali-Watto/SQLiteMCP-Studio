//! Small reusable widgets: toasts, confirm and prompt dialogs, switch, badge, banners, buttons.

use super::theme::*;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Response, RichText, Sense, Stroke,
    Ui, Vec2,
};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Write,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub text: String,
    pub until: Instant,
}

/// Short messages in the bottom-right corner; at most five, each for a few seconds.
#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.push_for(kind, text, Duration::from_millis(4000));
    }

    pub fn push_for(&mut self, kind: ToastKind, text: impl Into<String>, ms: Duration) {
        self.next_id += 1;
        if self.list.len() >= 5 {
            self.list.remove(0);
        }
        self.list.push(Toast {
            id: self.next_id,
            kind,
            text: text.into(),
            until: Instant::now() + ms,
        });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Error, text);
    }

    pub fn success(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Success, text);
    }

    #[cfg(test)]
    pub fn texts(&self) -> Vec<&str> {
        self.list.iter().map(|t| t.text.as_str()).collect()
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.list.retain(|t| t.until > now);
        let Some(next) = self.list.iter().map(|t| t.until).min() else {
            return;
        };
        // Wake up exactly when the next toast expires; no polling in between.
        ctx.request_repaint_after(next - now);
        let mut dismissed = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(384.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                for t in &self.list {
                    let (fill, stroke) = match t.kind {
                        ToastKind::Success => (EMERALD_950, EMERALD_700),
                        ToastKind::Error => (RED_950, RED_700),
                        ToastKind::Write => (AMBER_950, AMBER_600),
                    };
                    Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.0, stroke))
                        .corner_radius(6)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(360.0);
                            ui.horizontal_top(|ui| {
                                let w = ui.available_width() - 22.0;
                                ui.add_sized(
                                    [w, 0.0],
                                    egui::Label::new(
                                        RichText::new(&t.text).font(mono(MONO)).color(ZINC_200),
                                    )
                                    .wrap(),
                                );
                                if icon_button(ui, super::icons::CLOSE, "Dismiss").clicked() {
                                    dismissed = Some(t.id);
                                }
                            });
                        });
                }
            });
        if let Some(id) = dismissed {
            self.list.retain(|t| t.id != id);
        }
    }
}

// ---------------------------------------------------------------------------
// Confirm dialog
// ---------------------------------------------------------------------------

/// A yes/no question shown as a modal. The caller keeps it until it is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm<A> {
    pub title: String,
    pub message: String,
    pub action: A,
}

impl<A: Clone> Confirm<A> {
    pub fn new(title: &str, message: impl Into<String>, action: A) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            action,
        }
    }

    /// `Some(true)` confirmed, `Some(false)` cancelled, `None` still open.
    pub fn show(&self, ctx: &egui::Context) -> Option<bool> {
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique(("confirm", &self.title))).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(super::icons::WARNING)
                        .color(AMBER_400)
                        .size(18.0),
                );
                ui.label(
                    RichText::new(&self.title)
                        .strong()
                        .size(15.0)
                        .color(ZINC_100),
                );
            });
            ui.add_space(6.0);
            ui.label(RichText::new(&self.message).color(ZINC_300));
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "OK", SKY_600).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        answer
    }
}

// ---------------------------------------------------------------------------
// Prompt dialog
// ---------------------------------------------------------------------------

/// Asks for one line of text in a modal. The caller keeps it until it is answered.
pub struct Prompt<A> {
    pub title: String,
    pub text: String,
    pub action: A,
    focus: bool,
}

impl<A> Prompt<A> {
    pub fn new(title: impl Into<String>, text: impl Into<String>, action: A) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            action,
            focus: true,
        }
    }

    /// `Some(Some(text))` confirmed, `Some(None)` cancelled, `None` still open.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Option<String>> {
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique(("prompt", &self.title))).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(
                RichText::new(&self.title)
                    .strong()
                    .size(15.0)
                    .color(ZINC_100),
            );
            ui.add_space(6.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .font(mono(MONO))
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.focus) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ok = !self.text.trim().is_empty();
                let clicked = ui
                    .add_enabled_ui(ok, |ui| primary_button(ui, "OK", SKY_600))
                    .inner
                    .clicked();
                if ok && (clicked || enter) {
                    answer = Some(Some(self.text.trim().to_string()));
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(None);
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(None);
        }
        answer
    }
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

/// Filled, rounded button (Open Database, Run).
pub fn primary_button(ui: &mut Ui, text: impl Into<String>, fill: Color32) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text.into()).color(Color32::WHITE).strong())
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(6),
    )
}

/// Outlined small button (pagination, export, saved-query actions).
pub fn outline_button(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text.into()).size(SMALL))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, ZINC_700))
            .corner_radius(4),
    )
}

/// A frameless glyph button with a tooltip.
pub fn icon_button(ui: &mut Ui, glyph: &str, tooltip: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(glyph).color(ZINC_400)).frame(false))
        .on_hover_text(tooltip)
}

/// A toggle switch with a label, like the status bar's Shared / Read-Write switches.
pub fn switch(ui: &mut Ui, on: bool, label: &str, on_color: Color32, text_on: Color32) -> Response {
    let font = FontId::proportional(SMALL);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let size = Vec2::new(32.0 + 8.0 + galley.size().x + 12.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let fade = |c: Color32| if enabled { c } else { c.linear_multiply(0.4) };
    if response.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), ZINC_800);
    }
    let track = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 6.0, rect.center().y - 8.0),
        Vec2::new(32.0, 16.0),
    );
    ui.painter().rect_filled(
        track,
        CornerRadius::same(8),
        fade(if on { on_color } else { ZINC_700 }),
    );
    let knob_x = if on {
        track.right() - 8.0
    } else {
        track.left() + 8.0
    };
    ui.painter().circle_filled(
        egui::pos2(knob_x, track.center().y),
        6.0,
        fade(Color32::WHITE),
    );
    let text_color = if on { text_on } else { ZINC_300 };
    ui.painter().galley(
        egui::pos2(track.right() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fade(text_color),
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, label));
    response
}

/// A tiny label in a box (PK, NN, UNIQUE).
pub fn badge(ui: &mut Ui, text: &str, amber: bool) {
    let (fg, bg, border) = if amber {
        (AMBER_300, AMBER_950, AMBER_700)
    } else {
        (ZINC_400, ZINC_800, ZINC_700)
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(3)
        .inner_margin(Margin::symmetric(3, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(fg));
        });
}

/// A rounded pill (execution time, rows affected).
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(mono(SMALL)).color(fg));
        });
}

/// Full-width error banner with a warning glyph.
pub fn error_banner(ui: &mut Ui, text: &str) {
    Frame::new()
        .fill(RED_950)
        .stroke(Stroke::new(1.0, RED_800))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(super::icons::WARNING).color(RED_200));
                ui.add(
                    egui::Label::new(RichText::new(text).font(mono(MONO)).color(RED_200))
                        .wrap()
                        .selectable(true),
                );
            });
        });
}

/// Full-width amber notice (truncated results).
pub fn warning_banner(ui: &mut Ui, text: &str) {
    Frame::new()
        .fill(AMBER_950)
        .stroke(Stroke::new(1.0, AMBER_800))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(SMALL).color(AMBER_200));
        });
}

/// Centered grey text filling the remaining space (empty states).
pub fn placeholder(ui: &mut Ui, text: &str, color: Color32) {
    ui.centered_and_justified(|ui| {
        ui.label(RichText::new(text).color(color));
    });
}

/// A bar across the panel with the given background and a bottom border.
pub fn bar_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(12, 6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_keep_the_last_five() {
        let mut t = Toasts::default();
        for i in 0..7 {
            t.push(ToastKind::Success, format!("m{i}"));
        }
        assert_eq!(t.texts(), ["m2", "m3", "m4", "m5", "m6"]);
    }
}
