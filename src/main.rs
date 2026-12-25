mod api;
mod app;
mod cache;
mod model;
mod theme;

use app::App;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rule34.5")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([880.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "rule34.5",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
