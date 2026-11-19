//! What drawing small text labels costs: 90 three-digit labels on a 1280×720 canvas (Tracker's point labels),
//! split into layout (shaping and glyph outlines) and the whole fill_text.
//! `cargo run --release -p engine --example textcost`

use engine::canvas::Canvas;
use std::time::Instant;

fn main() {
    let mut c = Canvas::new(1280, 720);
    let font = "500 15px \"IBM Plex Mono\", ui-monospace, monospace";
    {
        let mut x = c.ctx();
        x.set_font(font);
        x.set_fill("#ffffff");
        x.fill_text("warm", 0.0, 0.0);
    }
    let spec = engine::fonts::FontSpec::parse(font);
    let t = Instant::now();
    for i in 0..90 {
        let _ = engine::fonts::layout(&spec, &format!("{i:03}"));
    }
    let layout = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    {
        let mut x = c.ctx();
        x.set_font(font);
        x.set_fill("#ffffff");
        for i in 0..90 {
            x.fill_text(&format!("{i:03}"), (i % 15) as f64 * 80.0, (i / 15) as f64 * 100.0 + 20.0);
        }
    }
    let fill = t.elapsed().as_secs_f64() * 1000.0;
    println!("90 labels: layout {layout:.1} ms, fill_text {fill:.1} ms in all");
}
