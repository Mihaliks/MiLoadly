#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
#![allow(non_snake_case)]
mod backend;
mod i18n;
mod model;
mod ui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let fixture = std::env::args_os().skip(1).collect::<Vec<_>>();
    let fixture = if fixture.len() == 2 && fixture[0] == "--fixture" {
        match std::fs::read(&fixture[1])
            .ok()
            .and_then(|bytes| serde_json::from_slice::<model::Status>(&bytes).ok())
        {
            Some(status) => Some(status),
            None => {
                eprintln!("Invalid fixture JSON");
                return Ok(());
            }
        }
    } else {
        None
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("MiLoadly")
        .with_inner_size([790.0, 680.0])
        .with_min_inner_size([650.0, 570.0])
        .with_drag_and_drop(true);
    if let Ok(icon) = image::load_from_memory(include_bytes!("../assets/AppIcon.png")) {
        let rgba = icon.thumbnail_exact(128, 128).to_rgba8();
        viewport = viewport.with_icon(egui::IconData {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "MiLoadly",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::MiLoadly::new(
                &cc.egui_ctx,
                backend::Runtime::discover(),
                fixture,
            )))
        }),
    )
}
