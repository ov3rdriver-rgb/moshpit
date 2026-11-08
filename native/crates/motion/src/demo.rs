//! A demo composition built in code: a dark solid, a spinning star repeated in a ring (its rotation an AE
//! expression), a pulsing rounded rectangle with a stroke, and "MOSHPIT" typing on with a text animator.

use effectcraft_color::Label;
use effectcraft_keyframe::{Keyframe, TextDoc, Value};
use effectcraft_project::build::{self, Ids};
use effectcraft_project::{Comp, Expression, ItemKind, LayerSource, Project, Solid};
use effectcraft_time::{FrameRate, Tick};

fn s(t: f64) -> Tick {
    Tick::from_seconds_f64(t)
}

/// The demo project: 1280×720, 30 fps, 4 s.
pub fn project() -> Project {
    let mut p = Project::default();
    let comp = Comp::new(1280, 720, FrameRate::FPS_30, s(4.0));
    let cid = p.add_item("Titles", Label::Sandstone, None, ItemKind::Comp(comp.clone().into()));
    let mut layers = vec![];

    // Text on top: "MOSHPIT", centred, typing on over the first two seconds (characters rise and fade in).
    let mut text = build::layer(&mut p, &comp, "Title", LayerSource::Text, (1280, 720), None);
    let doc = TextDoc { text: "MOSHPIT".into(), size: 180.0, fill: [1.0, 1.0, 1.0, 1.0], tracking: 40.0, justify: effectcraft_keyframe::Justify::Center, ..Default::default() };
    text.props.prop_mut("text/sourceText").unwrap().value = Value::Text(Box::new(doc));
    text.props.prop_mut("transform/position").unwrap().value = Value::Vec3([640.0, 420.0, 0.0]);
    let mut next = p.next_id;
    let mut ids = Ids(&mut next);
    let mut props = build::text_anim_props(&mut ids, "position", false);
    props[0].value = Value::Vec3([0.0, 120.0, 0.0]);
    let mut op = build::text_anim_props(&mut ids, "opacity", false);
    op[0].value = Value::Scalar(0.0);
    props.extend(op);
    let mut anim = build::text_animator(&mut ids, "Type on", props);
    anim.prop_mut("selectors/rangeSelector/start").unwrap().keys = vec![Keyframe::new(s(0.2), Value::Scalar(0.0)), Keyframe::new(s(2.0), Value::Scalar(100.0))];
    p.next_id = next;
    find_group(&mut text.props, "animators").children.push(anim.into());
    layers.push(text);

    // A rounded rectangle frame that pulses in scale.
    let mut frame = build::layer(&mut p, &comp, "Frame", LayerSource::Shape, (1280, 720), None);
    let mut next = p.next_id;
    let mut ids = Ids(&mut next);
    let rect = build::shape_rect(&mut ids, [1000.0, 420.0], [0.0, 0.0], 40.0);
    let stroke = build::shape_stroke(&mut ids, [1.0, 0.25, 0.55, 1.0], 14.0);
    let g = build::shape_group(&mut ids, "Frame", vec![rect, stroke]);
    p.next_id = next;
    frame.props.sub_mut("contents").unwrap().children.push(g.into());
    frame.props.prop_mut("transform/position").unwrap().value = Value::Vec3([640.0, 360.0, 0.0]);
    frame.props.prop_mut("transform/scale").unwrap().keys = vec![
        Keyframe::new(s(0.0), Value::Vec3([90.0, 90.0, 100.0])),
        Keyframe::new(s(2.0), Value::Vec3([105.0, 105.0, 100.0])),
        Keyframe::new(s(4.0), Value::Vec3([90.0, 90.0, 100.0])),
    ];
    layers.push(frame);

    // A ring of stars (a repeater), spun by an expression.
    let mut stars = build::layer(&mut p, &comp, "Stars", LayerSource::Shape, (1280, 720), None);
    let mut next = p.next_id;
    let mut ids = Ids(&mut next);
    let star = build::shape_star(&mut ids, true, 5.0, [0.0, -260.0], 60.0, 26.0);
    let fill = build::shape_fill(&mut ids, [0.2, 0.9, 1.0, 1.0]);
    let g = build::shape_group(&mut ids, "Star", vec![star, fill]);
    let rep = build::shape_repeater(&mut ids, 12.0, [0.0, 0.0]);
    p.next_id = next;
    let contents = stars.props.sub_mut("contents").unwrap();
    contents.children.push(g.into());
    contents.children.push(rep.into());
    if let Some(r) = stars.props.prop_mut("contents/repeater/transform/rotation") {
        r.value = Value::Scalar(30.0);
    }
    stars.props.prop_mut("transform/position").unwrap().value = Value::Vec3([640.0, 360.0, 0.0]);
    stars.props.prop_mut("transform/rotation").unwrap().expr = Some(Expression { text: "time * 45".into(), enabled: true });
    layers.push(stars);

    // The background.
    let sid = p.add_item("Night", Label::Red, None, ItemKind::Solid(Solid { color: [0.05, 0.03, 0.12], width: 1280, height: 720, pixel_aspect: 1.0 }));
    layers.push(build::layer(&mut p, &comp, "Night", LayerSource::Solid { item: sid }, (1280, 720), None));

    let c = p.comp_mut(cid).unwrap();
    for l in layers {
        c.layers.push(l);
    }
    p
}

fn find_group<'a>(g: &'a mut effectcraft_project::PropGroup, id: &str) -> &'a mut effectcraft_project::PropGroup {
    let text = g.sub_mut("text").expect("a text layer");
    text.sub_mut(id).expect("text animators")
}

/// A footage item, as EffectCraft's import would describe the file.
pub fn footage(kind: effectcraft_project::FootageKind, path: &str, size: (u32, u32), fps: f64, seconds: f64) -> effectcraft_project::Footage {
    use effectcraft_project::{Footage, FootageKind};
    let video = kind == FootageKind::Video;
    Footage {
        path: path.into(),
        kind,
        width: size.0,
        height: size.1,
        frame_rate: if video { FrameRate::from_f64(fps) } else { FrameRate::FPS_30 },
        duration: if video { s(seconds) } else { Tick::ZERO },
        has_video: true,
        ..Default::default()
    }
}

/// A 1280×720, 30 fps, 2 s comp of footage: `video` filling the frame, `still` (a path relative to the project is
/// fine) on top at half size in the top-left quarter, and a title over both.
pub fn footage_project(video: (&str, (u32, u32), f64, f64), still: (&str, (u32, u32))) -> Project {
    use effectcraft_project::FootageKind;
    let mut p = Project::default();
    let comp = Comp::new(1280, 720, FrameRate::FPS_30, s(2.0));
    let cid = p.add_item("Footage", Label::Sandstone, None, ItemKind::Comp(comp.clone().into()));
    let vid = p.add_item("clip", Label::Aqua, None, ItemKind::Footage(footage(FootageKind::Video, video.0, video.1, video.2, video.3)));
    let sid = p.add_item("still", Label::Aqua, None, ItemKind::Footage(footage(FootageKind::Still, still.0, still.1, 0.0, 0.0)));

    let mut title = build::layer(&mut p, &comp, "Title", LayerSource::Text, (1280, 720), None);
    let doc = TextDoc { text: "FOOTAGE".into(), size: 120.0, fill: [1.0, 1.0, 1.0, 1.0], justify: effectcraft_keyframe::Justify::Center, ..Default::default() };
    title.props.prop_mut("text/sourceText").unwrap().value = Value::Text(Box::new(doc));
    title.props.prop_mut("transform/position").unwrap().value = Value::Vec3([640.0, 640.0, 0.0]);

    let mut st = build::layer(&mut p, &comp, "still", LayerSource::Footage { item: sid }, still.1, None);
    // Fit the still to 640×360 with its centre at the centre of the top-left quarter.
    let k = 100.0 * (640.0 / still.1.0 as f64).min(360.0 / still.1.1 as f64);
    st.props.prop_mut("transform/scale").unwrap().value = Value::Vec3([k, k, 100.0]);
    st.props.prop_mut("transform/position").unwrap().value = Value::Vec3([320.0, 180.0, 0.0]);

    let mut vl = build::layer(&mut p, &comp, "clip", LayerSource::Footage { item: vid }, video.1, None);
    let k = 100.0 * (1280.0 / video.1.0 as f64).max(720.0 / video.1.1 as f64);
    vl.props.prop_mut("transform/scale").unwrap().value = Value::Vec3([k, k, 100.0]);
    vl.props.prop_mut("transform/position").unwrap().value = Value::Vec3([640.0, 360.0, 0.0]);

    let c = p.comp_mut(cid).unwrap();
    c.layers.extend([title, st, vl]);
    p
}

/// Write the demo project to `path`.
pub fn write(path: &str) -> Result<(), String> {
    std::fs::write(path, project().to_json()).map_err(|e| format!("{path}: {e}"))
}
