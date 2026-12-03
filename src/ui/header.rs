use super::theme::{ICE, NAVY, display_family};
use crate::i18n::I18n;
use eframe::egui::{self, Color32, Frame, Rect, RichText, Stroke, pos2, vec2};

pub(super) fn show(ui: &mut egui::Ui, i18n: &mut I18n) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), ui.spacing().interact_size.y),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let mut selected = i18n.current().to_owned();
            let name = i18n
                .languages()
                .find(|(id, _)| *id == i18n.current())
                .map_or(i18n.current(), |(_, name)| name);
            egui::ComboBox::from_id_salt("language")
                .width(112.0)
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (id, name) in i18n.languages() {
                        ui.selectable_value(&mut selected, id.to_owned(), name);
                    }
                });
            ui.label(i18n.text("language"));
            if selected != i18n.current() {
                i18n.select(selected);
                ui.ctx().request_repaint();
            }
        },
    );
    Frame::new()
        .fill(NAVY)
        .corner_radius(14)
        .inner_margin(22)
        .show(ui, |ui| {
            let width = ui.available_width();
            let art_width = (width * 0.40).min(430.0);
            let (rect, _) = ui.allocate_exact_size(
                vec2(width, if width >= 620.0 { 124.0 } else { 104.0 }),
                egui::Sense::hover(),
            );
            let wide = width >= 620.0;
            let art_width = if wide {
                art_width
            } else if width >= 346.0 {
                96.0
            } else {
                54.0
            };
            let art = Rect::from_min_max(
                pos2(rect.right() - art_width, rect.top()),
                rect.right_bottom(),
            );
            draw_lanes(ui, art);
            let text_rect = rect.with_max_x(art.left() - 16.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
                ui.set_width(text_rect.width());
                ui.add_space(if wide { 17.0 } else { 8.0 });
                ui.add(
                    egui::Label::new(
                        RichText::new(crate::APP_NAME)
                            .family(display_family())
                            .size(if wide { 35.0 } else { 25.0 })
                            .color(Color32::WHITE),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(RichText::new(i18n.text("subtitle")).size(14.0).color(ICE))
                        .wrap(),
                );
            });
        });
}

fn draw_lanes(ui: &egui::Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let height = rect.height();
    let lane_width = rect.width() / 4.0;
    let lane_fill = Color32::from_rgb(31, 54, 94);
    let beat_line = Stroke::new(1.0_f32, Color32::from_rgb(64, 94, 135));
    let mint = Color32::from_rgb(138, 224, 202);
    for lane in 0..4 {
        let x = rect.left() + lane_width * lane as f32;
        painter.rect_filled(
            Rect::from_min_size(pos2(x + 1.5, rect.top()), vec2(lane_width - 3.0, height)),
            4,
            lane_fill,
        );
    }
    for fraction in [0.16, 0.34, 0.52, 0.70] {
        let y = rect.top() + fraction * height;
        painter.hline(rect.x_range(), y, beat_line);
    }
    let judgment_y = rect.top() + 0.86 * height;
    painter.hline(rect.x_range(), judgment_y, Stroke::new(1.5_f32, ICE));
    for (lane, beat, hold, color) in [
        (0, 0.34, 0.0, ICE),
        (1, 0.70, 0.34, mint),
        (2, 0.34, 0.0, ICE),
        (3, 0.52, 0.0, mint),
        (3, 0.16, 0.0, ICE),
        (0, 0.70, 0.0, mint),
    ] {
        let x = rect.left() + lane_width * (lane as f32 + 0.5);
        let y = rect.top() + height * beat;
        let note_width = (lane_width * 0.64).min(66.0);
        if hold > 0.0 {
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(x, y - hold * height / 2.0),
                    vec2(note_width * 0.54, hold * height),
                ),
                3,
                Color32::from_rgb(70, 139, 150),
            );
        }
        painter.rect_filled(
            Rect::from_center_size(pos2(x, y), vec2(note_width, 8.0)),
            3,
            color,
        );
    }
}
