mod header;
mod theme;

use crate::i18n::I18n;
use crate::view_model::{ChartSummary, DIFFICULTIES, LEVELS, RatingPreview, ViewModel};
use eframe::egui::{self, Color32, Frame, RichText, Stroke, vec2};
use std::path::{Path, PathBuf};
use theme::{
    ACCENT, ERROR, FOCUS, LINE, MUTED, NAVY, PAPER, SELECTED, SURFACE, button, heading, muted,
    panel,
};

pub struct App {
    view_model: ViewModel,
    i18n: I18n,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        workspace: PathBuf,
        input: Option<PathBuf>,
        i18n: I18n,
    ) -> Self {
        theme::configure(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let mut view_model = ViewModel::new(workspace, move || ctx.request_repaint());
        if let Some(path) = input {
            view_model.open(path);
        }
        Self { view_model, i18n }
    }

    fn pick_input(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_directory(self.view_model.workspace())
            .add_filter(self.i18n.text("file_filter"), &["osz", "osu"])
            .pick_file()
        {
            self.view_model.open(path);
        }
    }

    fn chart_card(&mut self, ui: &mut egui::Ui) {
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                heading(ui, self.i18n.text("charts"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(
                        ui,
                        self.i18n.text("choose_file"),
                        !self.view_model.is_busy(),
                        false,
                    )
                    .on_hover_text("Ctrl + O")
                    .clicked()
                    {
                        self.pick_input();
                    }
                });
            });
            ui.separator();
            if let Some(input) = self.view_model.pending_input() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    muted(
                        ui,
                        self.i18n.format("opening", &[("file", &filename(input))]),
                    );
                });
            } else if let Some(source) = self.view_model.source() {
                ui.add(
                    egui::Label::new(RichText::new(&source.title).size(25.0).color(NAVY).strong())
                        .wrap(),
                );
                muted(ui, &source.artist);
                ui.add(
                    egui::Label::new(
                        RichText::new(filename(&source.path))
                            .size(12.0)
                            .color(MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(display_path(&source.path));
                if !source.warnings.is_empty() {
                    ui.label(
                        RichText::new(self.i18n.count("skipped_charts", source.warnings.len()))
                            .color(ERROR),
                    );
                    for warning in &source.warnings {
                        ui.add(
                            egui::Label::new(RichText::new(self.i18n.error(warning)).color(ERROR))
                                .wrap(),
                        );
                    }
                }
                let count = source.charts.len();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.i18n.count("chart_count", count)).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let all = self.view_model.selected_count() == count;
                        if button(
                            ui,
                            if all {
                                self.i18n.text("cancel_selection")
                            } else {
                                self.i18n.text("select_all")
                            },
                            true,
                            false,
                        )
                        .clicked()
                        {
                            self.view_model.toggle_all_charts();
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .id_salt("maps")
                    .max_height(300.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let mut changes = Vec::new();
                        if let Some(source) = self.view_model.source() {
                            for (index, chart) in source.charts.iter().enumerate() {
                                if let Some(selected) = ui
                                    .push_id(index, |ui| chart_row(ui, chart, &self.i18n))
                                    .inner
                                {
                                    changes.push((index, selected));
                                }
                            }
                        }
                        for (index, selected) in changes {
                            self.view_model.select_chart(index, selected);
                        }
                    });
            } else if self.view_model.is_busy() {
                muted(ui, self.i18n.text("exporting"));
            } else {
                let hovering = ui.input(|input| !input.raw.hovered_files.is_empty());
                Frame::new()
                    .fill(if hovering { SELECTED } else { SURFACE })
                    .stroke(Stroke::new(
                        if hovering { 2.0_f32 } else { 1.0 },
                        if hovering { FOCUS } else { LINE },
                    ))
                    .corner_radius(8)
                    .inner_margin(24)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(22.0);
                        ui.label(
                            RichText::new(if hovering {
                                self.i18n.text("drop_release")
                            } else {
                                self.i18n.text("drop_files")
                            })
                            .size(21.0)
                            .color(NAVY)
                            .strong(),
                        );
                        muted(ui, self.i18n.text("drop_help"));
                        ui.add_space(22.0);
                    });
            }
        });
    }

    fn settings_card(&mut self, ui: &mut egui::Ui) {
        let (auto_level, auto_stars) = match self.view_model.rating_preview() {
            RatingPreview::NoSelection => (
                self.i18n.text("auto").to_owned(),
                self.i18n.text("auto").to_owned(),
            ),
            RatingPreview::Single { level, difficulty } => (
                self.i18n.format("auto_value", &[("value", &level)]),
                self.i18n.format("auto_value", &[("value", &difficulty)]),
            ),
            RatingPreview::Multiple => (
                self.i18n.text("auto_per_chart").to_owned(),
                self.i18n.text("auto_per_chart").to_owned(),
            ),
        };
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            heading(ui, self.i18n.text("settings"));
            ui.separator();
            ui.add_enabled_ui(!self.view_model.is_busy(), |ui| {
                ui.label(RichText::new(self.i18n.text("output_dir")).strong());
                ui.horizontal(|ui| {
                    if button(ui, self.i18n.text("change"), true, false).clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_directory(self.view_model.workspace())
                            .pick_folder()
                    {
                        self.view_model.set_output(path);
                    }
                    path_label(ui, &self.view_model.options().output);
                });
                ui.add_space(2.0);
                egui::Grid::new("settings")
                    .num_columns(2)
                    .spacing(vec2(14.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(self.i18n.text("level"));
                        let level = rating_picker(
                            ui,
                            "level",
                            self.view_model.options().level,
                            auto_level,
                            LEVELS,
                        );
                        self.view_model.set_level(level);
                        ui.end_row();

                        ui.label(self.i18n.text("difficulty"));
                        let difficulty = rating_picker(
                            ui,
                            "stars",
                            self.view_model.options().difficulty,
                            auto_stars,
                            DIFFICULTIES,
                        );
                        self.view_model.set_difficulty(difficulty);
                        ui.end_row();

                        ui.label(self.i18n.text("offset"));
                        let mut offset = self.view_model.options().offset_ms;
                        if ui
                            .add(
                                egui::DragValue::new(&mut offset)
                                    .speed(1.0)
                                    .fixed_decimals(1)
                                    .suffix(" ms"),
                            )
                            .on_hover_text(self.i18n.text("offset_help"))
                            .changed()
                        {
                            self.view_model.set_offset_ms(offset);
                        }
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.separator();
                ui.label(RichText::new("FFmpeg").strong());
                if let Some(path) = self.view_model.ffmpeg() {
                    path_label(ui, path);
                } else {
                    muted(ui, self.i18n.text("ffmpeg_help"));
                }
                ui.horizontal_wrapped(|ui| {
                    if button(ui, self.i18n.text("choose_program"), true, false).clicked() {
                        let dialog = rfd::FileDialog::new();
                        #[cfg(windows)]
                        let dialog = dialog.add_filter(self.i18n.text("program_filter"), &["exe"]);
                        if let Some(path) = dialog.pick_file() {
                            self.view_model.set_ffmpeg(Some(path));
                        }
                    }
                    if button(
                        ui,
                        self.i18n.text("use_path"),
                        self.view_model.options().ffmpeg.is_some(),
                        false,
                    )
                    .clicked()
                    {
                        self.view_model.set_ffmpeg(None);
                    }
                });
            });
        });
    }

    fn error_banner(&self, ui: &mut egui::Ui) {
        if let Some(message) = self.view_model.message() {
            panel()
                .fill(Color32::from_rgb(253, 236, 236))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(RichText::new(self.i18n.error(message)).color(ERROR))
                            .wrap(),
                    );
                });
        }
    }

    fn status(&self, ui: &mut egui::Ui) {
        let Some(progress) = self.view_model.progress() else {
            return;
        };
        let total = progress.total();
        let completed = progress.outcomes().len();
        let saved = progress.saved();
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            heading(ui, self.i18n.text("results"));
            ui.add(
                egui::ProgressBar::new(completed as f32 / total as f32)
                    .fill(ACCENT)
                    .desired_height(20.0)
                    .text(format!("{completed} / {total}")),
            );
            muted(
                ui,
                self.i18n.format(
                    "export_counts",
                    &[("saved", &saved), ("failed", &(completed - saved))],
                ),
            );
            for outcome in progress.outcomes() {
                let version = outcome
                    .version
                    .as_deref()
                    .unwrap_or_else(|| self.i18n.text("unnamed_chart"));
                match &outcome.result {
                    Ok(path) => {
                        ui.label(self.i18n.format(
                            "export_outcome",
                            &[("chart", &version), ("detail", &filename(path))],
                        ));
                    }
                    Err(error) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(self.i18n.format(
                                    "export_outcome",
                                    &[("chart", &version), ("detail", &self.i18n.error(error))],
                                ))
                                .color(ERROR),
                            )
                            .wrap(),
                        );
                    }
                }
            }
        });
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        let selected = self.view_model.selected_count();
        if ui.available_width() >= 560.0 {
            ui.horizontal(|ui| {
                muted(ui, self.i18n.count("selected_count", selected));
                if self.view_model.is_busy() {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.export_button(ui);
                    self.output_button(ui);
                });
            });
        } else {
            ui.horizontal(|ui| {
                muted(ui, self.i18n.count("selected_count", selected));
                if self.view_model.is_busy() {
                    ui.spinner();
                }
            });
            ui.horizontal_wrapped(|ui| {
                self.output_button(ui);
                self.export_button(ui);
            });
        }
    }

    fn export_button(&mut self, ui: &mut egui::Ui) {
        if button(
            ui,
            self.i18n.text("export_selected"),
            self.view_model.can_export(),
            true,
        )
        .clicked()
        {
            self.view_model.export();
        }
    }

    fn output_button(&mut self, ui: &mut egui::Ui) {
        if button(
            ui,
            self.i18n.text("open_output"),
            self.view_model.can_open_output(),
            false,
        )
        .clicked()
        {
            self.view_model.open_output();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.view_model.poll();
        if !self.view_model.is_busy() {
            if let Some(path) = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .find_map(|file| file.path.clone())
            }) {
                self.view_model.open(path);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::O)) {
                self.pick_input();
            }
        }
        egui::TopBottomPanel::bottom("actions")
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| self.actions(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(SURFACE).inner_margin(20))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("main")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        header::show(ui, &mut self.i18n);
                        ui.add_space(8.0);
                        self.error_banner(ui);
                        if ui.available_width() >= 840.0 {
                            let settings_width = (ui.available_width() * 0.36).clamp(292.0, 390.0);
                            let charts_width = ui.available_width() - settings_width - 12.0;
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                ui.vertical(|ui| {
                                    ui.set_width(charts_width);
                                    self.chart_card(ui);
                                });
                                ui.vertical(|ui| {
                                    ui.set_width(settings_width);
                                    self.settings_card(ui);
                                });
                            });
                        } else {
                            self.chart_card(ui);
                            self.settings_card(ui);
                        }
                        self.status(ui);
                    });
            });
    }
}

fn chart_row(ui: &mut egui::Ui, chart: &ChartSummary, i18n: &I18n) -> Option<bool> {
    let mut selected = chart.is_selected();
    let fill = if selected { SELECTED } else { SURFACE };
    let (slot, stars) = chart.suggested_rating;
    let rating = chart.osu_stars.map_or_else(
        || format!("OD {:.1}", chart.overall_difficulty),
        |stars| format!("{stars:.2} ★"),
    );
    Frame::new()
        .fill(fill)
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let response = ui
                .checkbox(
                    &mut selected,
                    RichText::new(
                        chart
                            .version
                            .as_deref()
                            .unwrap_or_else(|| i18n.text("unnamed_chart")),
                    )
                    .size(15.0)
                    .color(NAVY)
                    .strong(),
                )
                .on_hover_text(i18n.format(
                    "chart_rating_tip",
                    &[("audio", &chart.audio), ("slot", &slot), ("stars", &stars)],
                ));
            if response.has_focus() {
                ui.painter().rect_stroke(
                    response.rect.expand(1.0),
                    5,
                    Stroke::new(1.5_f32, FOCUS),
                    egui::StrokeKind::Outside,
                );
            }
            ui.indent("chart-details", |ui| {
                ui.horizontal_wrapped(|ui| {
                    muted(ui, rating);
                    muted(ui, format!("{:.0} BPM", chart.bpm));
                    muted(ui, i18n.count("note_count", chart.note_count));
                });
            });
        });
    (selected != chart.is_selected()).then_some(selected)
}

fn rating_picker(
    ui: &mut egui::Ui,
    id: &str,
    mut value: Option<u8>,
    auto: String,
    choices: impl IntoIterator<Item = u8>,
) -> Option<u8> {
    let label = value.map_or_else(|| auto.clone(), |value| value.to_string());
    egui::ComboBox::from_id_salt(id)
        .width(124.0)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut value, None, auto);
            for choice in choices {
                ui.selectable_value(&mut value, Some(choice), choice.to_string());
            }
        });
    value
}

fn path_label(ui: &mut egui::Ui, path: &Path) {
    let path = display_path(path);
    ui.add(egui::Label::new(RichText::new(&path).color(MUTED)).truncate())
        .on_hover_text(&path);
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}
