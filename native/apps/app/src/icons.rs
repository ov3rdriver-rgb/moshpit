//! Icon buttons for the transport and the timeline toolbar, drawn with the painter (egui has no icon font, and
//! symbol glyphs fall back to boxes). Each icon is drawn in a unit square, x and y in -1..1.

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};

use crate::theme::T;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Start,
    End,
    Reverse,
    Stop,
    Play,
    Pause,
    Loop,
    PrevFrame,
    NextFrame,
    MarkIn,
    MarkOut,
    Select,
    Trim,
    Blade,
    Pencil,
    Insert,
    Overwrite,
    Replace,
    Split,
    Delete,
    RippleDelete,
    CloseGap,
    Magnet,
    Link,
    Lock,
    Flag,
    ZoomOut,
    ZoomIn,
    Fit,
    Speaker,
    Mute,
    Mixer,
    Add,
    View,
}

/// An icon button `w` wide: lit when `on`, greyed when the ui is disabled.
pub fn button_w(ui: &mut Ui, icon: Icon, on: bool, tip: &str, w: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    let p = ui.painter();
    let hovered = enabled && resp.hovered();
    if on {
        p.rect_filled(rect, T.radius as f32, T.accent.gamma_multiply(0.22));
    } else if hovered {
        p.rect_filled(rect, T.radius as f32, T.raised);
    }
    let col = if !enabled {
        T.dim.gamma_multiply(0.5)
    } else if on {
        T.accent
    } else if hovered {
        T.selected
    } else {
        T.text
    };
    draw(p, icon, rect.shrink2(vec2((w - 14.0) / 2.0, 4.0)), col);
    resp.on_hover_text(tip)
}

/// A 26-pixel icon button.
pub fn button(ui: &mut Ui, icon: Icon, on: bool, tip: &str) -> Response {
    button_w(ui, icon, on, tip, 26.0)
}

/// An icon button that's enabled only when `enabled`.
pub fn button_if(ui: &mut Ui, enabled: bool, icon: Icon, tip: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| button(ui, icon, false, tip)).inner
}

/// A thin vertical divider between groups of buttons.
pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range().shrink(3.0), Stroke::new(1.0, T.line));
}

/// Draw `icon` in `r` (about 14 px square).
pub fn draw(p: &egui::Painter, icon: Icon, r: Rect, c: Color32) {
    let half = r.width().min(r.height()) / 2.0;
    let o = r.center();
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * half, o.y + y * half) };
    let poly = |pts: &[(f32, f32)]| Shape::convex_polygon(pts.iter().map(|&(x, y)| at(x, y)).collect(), c, Stroke::NONE);
    let line = |pts: &[(f32, f32)], w: f32| Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), Stroke::new(w, c));
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Shape::rect_filled(Rect::from_two_pos(at(x0, y0), at(x1, y1)), 0.5, c);
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32, w: f32| Shape::rect_stroke(Rect::from_two_pos(at(x0, y0), at(x1, y1)), 1.0, Stroke::new(w, c), egui::StrokeKind::Middle);
    let s = 1.4;
    let shapes: Vec<Shape> = match icon {
        Icon::Start => vec![rect(-0.9, -0.75, -0.65, 0.75), poly(&[(0.1, -0.75), (0.1, 0.75), (-0.6, 0.0)]), poly(&[(0.85, -0.75), (0.85, 0.75), (0.15, 0.0)])],
        Icon::End => vec![rect(0.65, -0.75, 0.9, 0.75), poly(&[(-0.1, -0.75), (0.6, 0.0), (-0.1, 0.75)]), poly(&[(-0.85, -0.75), (-0.15, 0.0), (-0.85, 0.75)])],
        Icon::Reverse => vec![poly(&[(0.6, -0.8), (0.6, 0.8), (-0.75, 0.0)])],
        Icon::Play => vec![poly(&[(-0.55, -0.8), (0.8, 0.0), (-0.55, 0.8)])],
        Icon::Stop => vec![rect(-0.6, -0.6, 0.6, 0.6)],
        Icon::Pause => vec![rect(-0.6, -0.75, -0.15, 0.75), rect(0.15, -0.75, 0.6, 0.75)],
        Icon::Loop => vec![
            line(&[(0.55, -0.55), (-0.75, -0.55), (-0.75, 0.15)], s),
            line(&[(-0.55, 0.55), (0.75, 0.55), (0.75, -0.15)], s),
            poly(&[(0.35, -0.9), (0.85, -0.55), (0.35, -0.2)]),
            poly(&[(-0.35, 0.2), (-0.85, 0.55), (-0.35, 0.9)]),
        ],
        Icon::PrevFrame => vec![line(&[(0.3, -0.7), (-0.35, 0.0), (0.3, 0.7)], 1.8)],
        Icon::NextFrame => vec![line(&[(-0.3, -0.7), (0.35, 0.0), (-0.3, 0.7)], 1.8)],
        Icon::MarkIn => vec![line(&[(0.1, -0.85), (-0.45, -0.85), (-0.45, 0.85), (0.1, 0.85)], 1.8), poly(&[(0.0, -0.4), (0.7, 0.0), (0.0, 0.4)])],
        Icon::MarkOut => vec![line(&[(-0.1, -0.85), (0.45, -0.85), (0.45, 0.85), (-0.1, 0.85)], 1.8), poly(&[(0.0, -0.4), (-0.7, 0.0), (0.0, 0.4)])],
        Icon::Select => vec![poly(&[(-0.55, -0.95), (0.55, 0.15), (0.0, 0.2), (-0.55, 0.65)]), line(&[(-0.05, 0.1), (0.3, 0.85)], 2.0)],
        Icon::Trim => vec![
            line(&[(-0.2, -0.85), (-0.55, -0.85), (-0.55, 0.85), (-0.2, 0.85)], s),
            line(&[(0.2, -0.85), (0.55, -0.85), (0.55, 0.85), (0.2, 0.85)], s),
            poly(&[(-0.95, 0.0), (-0.7, -0.3), (-0.7, 0.3)]),
            poly(&[(0.95, 0.0), (0.7, -0.3), (0.7, 0.3)]),
        ],
        Icon::Blade => vec![frame(-0.85, -0.55, 0.85, 0.55, 1.5), rect(-0.45, -0.1, 0.45, 0.1), rect(-0.95, -0.12, -0.75, 0.12), rect(0.75, -0.12, 0.95, 0.12)],
        Icon::Pencil => vec![poly(&[(0.45, -0.9), (0.85, -0.5), (-0.4, 0.75), (-0.8, 0.35)]), poly(&[(-0.8, 0.45), (-0.5, 0.75), (-0.95, 0.9)])],
        Icon::Insert => vec![rect(-0.95, 0.15, -0.3, 0.85), rect(0.3, 0.15, 0.95, 0.85), line(&[(0.0, -0.95), (0.0, 0.1)], s), poly(&[(-0.3, -0.15), (0.3, -0.15), (0.0, 0.3)])],
        Icon::Overwrite => vec![frame(-0.85, 0.2, 0.85, 0.85, 1.0), rect(-0.4, 0.2, 0.4, 0.85), line(&[(0.0, -0.95), (0.0, -0.15)], s), poly(&[(-0.3, -0.35), (0.3, -0.35), (0.0, 0.1)])],
        Icon::Replace => vec![
            rect(-0.85, 0.25, 0.85, 0.85),
            line(&[(-0.5, -0.1), (-0.5, -0.7), (0.5, -0.7)], s),
            poly(&[(0.45, -0.95), (0.85, -0.7), (0.45, -0.45)]),
        ],
        Icon::Split => vec![rect(-0.95, -0.45, -0.2, 0.45), rect(0.2, -0.45, 0.95, 0.45), line(&[(0.0, -0.95), (0.0, 0.95)], 1.2)],
        Icon::Delete => vec![
            line(&[(-0.8, -0.6), (0.8, -0.6)], s),
            line(&[(-0.25, -0.6), (-0.25, -0.9), (0.25, -0.9), (0.25, -0.6)], 1.2),
            line(&[(-0.55, -0.45), (-0.45, 0.9), (0.45, 0.9), (0.55, -0.45)], s),
        ],
        Icon::RippleDelete => vec![
            line(&[(-0.2, -0.6), (0.9, -0.6)], s),
            line(&[(0.1, -0.45), (0.2, 0.9), (0.75, 0.9), (0.85, -0.45)], s),
            line(&[(-0.95, 0.15), (-0.1, 0.15)], s),
            poly(&[(-0.95, 0.15), (-0.6, -0.15), (-0.6, 0.45)]),
        ],
        Icon::CloseGap => vec![
            rect(-0.95, -0.45, -0.7, 0.45),
            rect(0.7, -0.45, 0.95, 0.45),
            poly(&[(-0.6, -0.4), (-0.05, 0.0), (-0.6, 0.4)]),
            poly(&[(0.6, -0.4), (0.05, 0.0), (0.6, 0.4)]),
        ],
        Icon::Magnet => {
            let mut arc: Vec<(f32, f32)> = (0..=12).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                (-0.55 * a.cos(), 0.1 + 0.55 * a.sin())
            }).collect();
            arc.insert(0, (-0.55, -0.85));
            arc.push((0.55, -0.85));
            vec![line(&arc, 3.0), rect(-0.85, -0.95, -0.25, -0.6), rect(0.25, -0.95, 0.85, -0.6)]
        }
        Icon::Link => {
            let ring = |cx: f32| -> Shape {
                Shape::rect_stroke(Rect::from_center_size(at(cx, 0.0), vec2(half * 1.05, half * 0.7)), half * 0.35, Stroke::new(1.6, c), egui::StrokeKind::Middle)
            };
            vec![ring(-0.4), ring(0.4)]
        }
        Icon::Lock => {
            let shackle: Vec<(f32, f32)> = (0..=10).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 10.0;
                (-0.42 * a.cos(), -0.25 - 0.55 * a.sin())
            }).collect();
            vec![line(&shackle, 1.6), rect(-0.7, -0.15, 0.7, 0.9)]
        }
        Icon::Flag => vec![line(&[(-0.65, -0.95), (-0.65, 0.95)], 1.6), poly(&[(-0.6, -0.9), (0.85, -0.5), (-0.6, -0.05)])],
        Icon::ZoomOut | Icon::ZoomIn => {
            let mut v = vec![
                Shape::circle_stroke(at(-0.2, -0.2), half * 0.6, Stroke::new(1.6, c)),
                line(&[(0.25, 0.25), (0.9, 0.9)], 2.2),
                line(&[(-0.5, -0.2), (0.1, -0.2)], 1.4),
            ];
            if icon == Icon::ZoomIn {
                v.push(line(&[(-0.2, -0.5), (-0.2, 0.1)], 1.4));
            }
            v
        }
        Icon::Fit => vec![
            line(&[(-0.95, -0.75), (-0.95, 0.75)], s),
            line(&[(0.95, -0.75), (0.95, 0.75)], s),
            line(&[(-0.6, 0.0), (0.6, 0.0)], s),
            poly(&[(-0.75, 0.0), (-0.4, -0.35), (-0.4, 0.35)]),
            poly(&[(0.75, 0.0), (0.4, -0.35), (0.4, 0.35)]),
        ],
        Icon::Speaker | Icon::Mute => {
            let mut v = vec![poly(&[(-0.9, -0.3), (-0.5, -0.3), (-0.5, 0.3), (-0.9, 0.3)]), poly(&[(-0.5, -0.3), (0.0, -0.8), (0.0, 0.8), (-0.5, 0.3)])];
            if icon == Icon::Mute {
                v.push(line(&[(0.3, -0.35), (0.9, 0.35)], 1.5));
                v.push(line(&[(0.3, 0.35), (0.9, -0.35)], 1.5));
            } else {
                for r in [0.4f32, 0.75] {
                    let arc: Vec<(f32, f32)> = (-4..=4).map(|i| {
                        let a = 0.85 * i as f32 / 4.0;
                        (0.05 + r * a.cos(), r * a.sin())
                    }).collect();
                    v.push(line(&arc, 1.3));
                }
            }
            v
        }
        Icon::Mixer => vec![
            line(&[(-0.6, -0.9), (-0.6, 0.9)], 1.0),
            line(&[(0.0, -0.9), (0.0, 0.9)], 1.0),
            line(&[(0.6, -0.9), (0.6, 0.9)], 1.0),
            rect(-0.85, 0.1, -0.35, 0.4),
            rect(-0.25, -0.55, 0.25, -0.25),
            rect(0.35, 0.35, 0.85, 0.65),
        ],
        Icon::Add => vec![line(&[(-0.8, 0.0), (0.8, 0.0)], 1.8), line(&[(0.0, -0.8), (0.0, 0.8)], 1.8)],
        Icon::View => vec![line(&[(-0.85, -0.6), (0.85, -0.6)], s), line(&[(-0.85, 0.0), (0.85, 0.0)], s), line(&[(-0.85, 0.6), (0.85, 0.6)], s)],
    };
    p.extend(shapes);
}
