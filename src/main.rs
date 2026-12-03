#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod converter;
mod i18n;
mod ui;
mod view_model;

const APP_NAME: &str = "YunYun Chart Bridge";

fn main() -> eframe::Result {
    let input = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let workspace = converter::workspace();
    let i18n = match i18n::I18n::load(&workspace.join("locales")) {
        Ok(i18n) => i18n,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(APP_NAME)
                .set_description(format!(
                    "{error:#}\nRestore the locales directory and restart the app."
                ))
                .show();
            std::process::exit(1);
        }
    };
    eframe::run_native(
        APP_NAME,
        eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([1040.0, 740.0])
                .with_min_inner_size([360.0, 540.0]),
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, workspace, input, i18n)))),
    )
}
