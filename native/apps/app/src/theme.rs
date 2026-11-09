//! The look: a plain neutral dark theme from a few tokens (NATIVE-PLAN §5.8: the look is undecided, so restyling
//! later is this one file).

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub struct Tokens {
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub playhead: Color32,
    /// Clip fills: picture, sound, selected outline.
    pub clip: Color32,
    pub mosh: Color32,
    pub sound: Color32,
    pub selected: Color32,
    pub gap: f32,
    pub radius: u8,
}

pub const T: Tokens = Tokens {
    bg: Color32::from_rgb(18, 18, 20),
    panel: Color32::from_rgb(26, 26, 29),
    raised: Color32::from_rgb(38, 38, 42),
    line: Color32::from_rgb(54, 54, 60),
    text: Color32::from_rgb(222, 222, 226),
    dim: Color32::from_rgb(140, 140, 148),
    accent: Color32::from_rgb(120, 160, 255),
    warn: Color32::from_rgb(240, 120, 100),
    playhead: Color32::from_rgb(255, 90, 90),
    clip: Color32::from_rgb(70, 92, 140),
    mosh: Color32::from_rgb(118, 82, 140),
    sound: Color32::from_rgb(62, 120, 96),
    selected: Color32::from_rgb(250, 250, 250),
    gap: 6.0,
    radius: 3,
};

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = T.panel;
    v.window_fill = T.panel;
    v.extreme_bg_color = T.bg;
    v.faint_bg_color = T.raised;
    v.override_text_color = Some(T.text);
    v.selection.bg_fill = T.accent.gamma_multiply(0.5);
    v.selection.stroke = Stroke::new(1.0, T.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, T.line);
    v.widgets.inactive.weak_bg_fill = T.raised;
    v.widgets.inactive.bg_fill = T.raised;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(T.radius);
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(T.gap, T.gap * 0.7);
        s.text_styles.insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(13.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(11.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional));
    });
}

/// The label colours of clips and sections (the project's CLIP_COLORS names, the Electron app's swatches).
pub const LABELS: [(&str, Color32); 16] = [
    ("orange", Color32::from_rgb(0xe8, 0x81, 0x2c)),
    ("apricot", Color32::from_rgb(0xf0, 0xa3, 0x5e)),
    ("yellow", Color32::from_rgb(0xe6, 0xc8, 0x4a)),
    ("lime", Color32::from_rgb(0xa3, 0xd6, 0x3a)),
    ("olive", Color32::from_rgb(0x7d, 0x8a, 0x2e)),
    ("green", Color32::from_rgb(0x3f, 0xae, 0x5a)),
    ("teal", Color32::from_rgb(0x2f, 0xa6, 0xa0)),
    ("navy", Color32::from_rgb(0x2c, 0x4a, 0x8a)),
    ("blue", Color32::from_rgb(0x3f, 0x7f, 0xe0)),
    ("purple", Color32::from_rgb(0x8a, 0x4f, 0xd0)),
    ("violet", Color32::from_rgb(0xb0, 0x5f, 0xd6)),
    ("pink", Color32::from_rgb(0xe0, 0x5f, 0xa3)),
    ("tan", Color32::from_rgb(0xc2, 0xa0, 0x7a)),
    ("beige", Color32::from_rgb(0xd8, 0xc8, 0xa8)),
    ("brown", Color32::from_rgb(0x8a, 0x5a, 0x3a)),
    ("chocolate", Color32::from_rgb(0x5e, 0x3a, 0x28)),
];

/// A label colour by name.
pub fn label(name: Option<&str>) -> Option<Color32> {
    let n = name?;
    LABELS.iter().find(|(k, _)| *k == n).map(|(_, c)| *c)
}

/// A row of swatches; a click gives the colour's name ("none" for the clear one).
pub fn swatches(ui: &mut egui::Ui) -> Option<&'static str> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for (name, c) in LABELS {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
            ui.painter().rect_filled(r, 2.0, c);
            if resp.on_hover_text(name).clicked() {
                picked = Some(name);
            }
        }
        if ui.small_button("none").clicked() {
            picked = Some("none");
        }
    });
    picked
}

/// A section heading in a panel.
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(T.gap * 0.5);
    ui.label(egui::RichText::new(text).strong().color(T.dim));
}
