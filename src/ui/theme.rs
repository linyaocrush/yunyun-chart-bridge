use eframe::egui::{self, Color32, FontFamily, Frame, RichText, Stroke, TextStyle, vec2};
use std::{fs, path::PathBuf};

pub(super) const SURFACE: Color32 = Color32::from_rgb(238, 244, 250);
pub(super) const PAPER: Color32 = Color32::from_rgb(248, 251, 254);
pub(super) const NAVY: Color32 = Color32::from_rgb(23, 43, 82);
pub(super) const ICE: Color32 = Color32::from_rgb(196, 234, 254);
pub(super) const INK: Color32 = Color32::from_rgb(39, 62, 94);
pub(super) const MUTED: Color32 = Color32::from_rgb(79, 104, 132);
pub(super) const LINE: Color32 = Color32::from_rgb(192, 209, 226);
pub(super) const ACCENT: Color32 = Color32::from_rgb(8, 107, 88);
pub(super) const FOCUS: Color32 = Color32::from_rgb(31, 100, 174);
pub(super) const SELECTED: Color32 = Color32::from_rgb(226, 242, 250);
pub(super) const ERROR: Color32 = Color32::from_rgb(149, 47, 49);

pub(super) fn configure(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(windows) = std::env::var_os("WINDIR") {
        let directory = PathBuf::from(windows).join("Fonts");
        for (name, file) in [
            ("segoe", "segoeui.ttf"),
            ("bahnschrift", "bahnschrift.ttf"),
            ("yahei", "msyh.ttc"),
        ] {
            if let Ok(data) = fs::read(directory.join(file)) {
                fonts
                    .font_data
                    .insert(name.into(), egui::FontData::from_owned(data).into());
            }
        }
    }
    let body = fonts.families.entry(FontFamily::Proportional).or_default();
    if fonts.font_data.contains_key("segoe") {
        body.insert(0, "segoe".into());
    }
    if fonts.font_data.contains_key("yahei") {
        body.push("yahei".into());
    }
    let mut display = body.clone();
    if fonts.font_data.contains_key("bahnschrift") {
        display.insert(0, "bahnschrift".into());
    }
    fonts.families.insert(display_family(), display);
    ctx.set_fonts(fonts);

    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    style
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(TextStyle::Button, egui::FontId::proportional(14.0));
    style.spacing.item_spacing = vec2(8.0, 7.0);
    style.spacing.interact_size = vec2(40.0, 34.0);
    style.visuals.panel_fill = SURFACE;
    style.visuals.window_fill = PAPER;
    style.visuals.extreme_bg_color = PAPER;
    style.visuals.selection.bg_fill = ICE;
    style.visuals.selection.stroke = Stroke::new(1.5_f32, FOCUS);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = 6.into();
        widget.weak_bg_fill = PAPER;
        widget.bg_fill = PAPER;
        widget.bg_stroke = Stroke::new(1.0_f32, LINE);
        widget.fg_stroke = Stroke::new(1.5_f32, INK);
    }
    for widget in [
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.weak_bg_fill = SELECTED;
        widget.bg_fill = SELECTED;
        widget.bg_stroke = Stroke::new(1.5_f32, FOCUS);
        widget.expansion = 0.0;
    }
    ctx.set_style(style);
}

pub(super) fn display_family() -> FontFamily {
    FontFamily::Name("display".into())
}

pub(super) fn panel() -> Frame {
    Frame::new().fill(PAPER).corner_radius(10).inner_margin(16)
}

pub(super) fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(21.0).color(NAVY).strong());
}

pub(super) fn muted(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(13.0).color(MUTED));
}

pub(super) fn button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    primary: bool,
) -> egui::Response {
    let label = RichText::new(text).size(14.0);
    let mut button = egui::Button::new(if primary && enabled {
        label.color(Color32::WHITE)
    } else {
        label
    });
    if primary && enabled {
        button = button.fill(ACCENT).stroke(Stroke::new(1.0_f32, ACCENT));
    }
    let response = ui.add_enabled(
        enabled,
        button.min_size(vec2(if primary { 140.0 } else { 78.0 }, 36.0)),
    );
    if response.has_focus() && enabled {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            7,
            Stroke::new(2.0_f32, FOCUS),
            egui::StrokeKind::Outside,
        );
    }
    response
}
