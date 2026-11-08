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

/// A section heading in a panel.
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(T.gap * 0.5);
    ui.label(egui::RichText::new(text).strong().color(T.dim));
}
