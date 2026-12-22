use eframe::egui::{self, Color32, FontId, RichText, Stroke, TextStyle, Vec2, pos2, vec2};

pub const CANVAS: Color32 = Color32::from_rgb(13, 18, 23);
pub const PANEL: Color32 = Color32::from_rgb(18, 24, 30);
pub const SURFACE: Color32 = Color32::from_rgb(24, 31, 39);
pub const INSET: Color32 = Color32::from_rgb(15, 21, 27);
pub const BORDER: Color32 = Color32::from_rgb(43, 56, 66);
pub const TEXT: Color32 = Color32::from_rgb(229, 237, 241);
pub const MUTED: Color32 = Color32::from_rgb(153, 173, 182);
pub const ACCENT: Color32 = Color32::from_rgb(114, 225, 204);
pub const WARNING: Color32 = Color32::from_rgb(245, 190, 114);
pub const ERROR: Color32 = Color32::from_rgb(255, 152, 150);
pub const INFO: Color32 = Color32::from_rgb(158, 193, 245);

pub fn install(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = 12.into();
    visuals.extreme_bg_color = INSET;
    visuals.faint_bg_color = SURFACE;
    visuals.text_edit_bg_color = Some(INSET);
    visuals.weak_text_color = Some(MUTED);
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = ERROR;
    visuals.selection.bg_fill = Color32::from_rgb(30, 69, 68);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    for (widget, fill, outline, foreground) in [
        (&mut visuals.widgets.noninteractive, PANEL, BORDER, TEXT),
        (&mut visuals.widgets.inactive, SURFACE, BORDER, TEXT),
        (
            &mut visuals.widgets.hovered,
            Color32::from_rgb(32, 46, 53),
            Color32::from_rgb(86, 127, 127),
            TEXT,
        ),
        (
            &mut visuals.widgets.active,
            Color32::from_rgb(31, 69, 66),
            ACCENT,
            TEXT,
        ),
        (&mut visuals.widgets.open, SURFACE, BORDER, TEXT),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0_f32, outline);
        widget.fg_stroke = Stroke::new(1.0_f32, foreground);
        widget.corner_radius = 7.into();
        widget.expansion = 0.0;
    }
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = vec2(12.0, 7.0);
        style.spacing.item_spacing = vec2(9.0, 9.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.text_edit_width = 240.0;
        style.text_styles.extend([
            (TextStyle::Heading, FontId::proportional(22.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]);
    });
}

pub fn panel(fill: Color32, margin: i8) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(margin)
}

pub fn card() -> egui::Frame {
    panel(SURFACE, 16)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(11)
}

pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(CANVAS).strong())
        .fill(ACCENT)
        .stroke(Stroke::new(1.0_f32, ACCENT))
        .min_size(vec2(94.0, 35.0))
}

pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(MUTED));
}

pub fn status(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}

pub fn line(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Label::new(text).truncate())
        .on_hover_text(text)
}

pub fn empty(ui: &mut egui::Ui, title: &str, description: &str) {
    card().fill(PANEL).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).strong());
        ui.weak(description);
    });
}

pub fn chip_mark(ui: &mut egui::Ui, size: f32) {
    let (bounds, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(bounds, 8, Color32::from_rgb(25, 51, 49));
    let center = bounds.center();
    let body = egui::Rect::from_center_size(center, Vec2::splat(size * 0.43));
    let line = Stroke::new(1.3_f32, ACCENT);
    painter.rect_stroke(body, 2, line, egui::StrokeKind::Inside);
    for offset in [-0.13, 0.0, 0.13].map(|ratio| ratio * size) {
        let x = center.x + offset;
        let y = center.y + offset;
        let pin = size * 0.09;
        painter.line_segment([pos2(x, body.top() - pin), pos2(x, body.top())], line);
        painter.line_segment([pos2(x, body.bottom()), pos2(x, body.bottom() + pin)], line);
        painter.line_segment([pos2(body.left() - pin, y), pos2(body.left(), y)], line);
        painter.line_segment([pos2(body.right(), y), pos2(body.right() + pin, y)], line);
    }
    painter.circle_filled(center, size * 0.075, ACCENT);
}
