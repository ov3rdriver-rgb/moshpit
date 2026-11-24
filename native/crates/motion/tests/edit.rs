//! The rack's motion operations on a project: layers added, renamed, reordered, duplicated, hidden and removed;
//! property rows with values at a time; keys from the key toggle; expressions; EffectCraft effects and shapes;
//! and each edit visible in the render.

use motion::edit::{self, Op, Row};
use motion::keyframe::Value;

fn render(p: &motion::Project, t: f64) -> engine::Frame {
    let doc = motion::doc_of(p, None);
    let key = format!("test:{}", doc.to_string().len()) + &format!("{:x}", engine::rng::hash_str(&doc.to_string()));
    motion::doc_frame(&key, &doc, t, 320, 180, &motion::NoMedia).unwrap().0
}

fn diff(a: &engine::Frame, b: &engine::Frame) -> f64 {
    a.data.iter().zip(&b.data).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.data.len() as f64
}

fn prop(rows: &[Row], name: &str) -> (u64, Value, bool, bool) {
    rows.iter()
        .find_map(|r| match r {
            Row::Prop { uid, name: n, value, animated, key_here, .. } if n == name => Some((*uid, value.clone(), *animated, *key_here)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no property {name}"))
}

#[test]
fn layers_properties_keys_and_effects() {
    let mut p = motion::new_project("Motion", 1280, 720, 30.0, 4.0);
    let blank = render(&p, 0.0);
    // A text layer: on top, drawn.
    let text = edit::apply(&mut p, &Op::Add { kind: "text".into(), name: None, shape: None }).unwrap().unwrap();
    let with_text = render(&p, 0.0);
    assert!(diff(&with_text, &blank) > 1.0, "the text draws");
    // A rectangle under it, then moved to the top.
    let rect = edit::apply(&mut p, &Op::Add { kind: "shape".into(), name: None, shape: Some("rectangle".into()) }).unwrap().unwrap();
    assert_eq!(edit::layers(&p).iter().map(|l| l.id).collect::<Vec<_>>(), vec![rect, text]);
    edit::apply(&mut p, &Op::Move { layer: text, to: 0 }).unwrap();
    assert_eq!(edit::layers(&p)[0].id, text);
    edit::apply(&mut p, &Op::Rename { layer: text, name: "Title".into() }).unwrap();
    assert_eq!(edit::layers(&p)[0].name, "Title");

    // Rows: transform, the text itself, the rectangle's contents.
    let rows = edit::rows(&p, text, 0.0);
    assert!(rows.iter().any(|r| matches!(r, Row::Group { name, .. } if name == "Transform")));
    let (pos, v, animated, _) = prop(&rows, "Position");
    assert!(!animated && matches!(v, Value::Vec3(_)));
    let rrows = edit::rows(&p, rect, 0.0);
    assert!(rrows.iter().any(|r| matches!(r, Row::Group { name, removable: true, .. } if name == "Rectangle")), "{rrows:?}");
    assert!(rrows.iter().any(|r| matches!(r, Row::Prop { name, .. } if name == "Size")));

    // The key toggle: a key at 0 s, the value set at 2 s keys there too; the position moves between them.
    edit::apply(&mut p, &Op::Animate { layer: text, prop: pos, on: true, t: 0.0 }).unwrap();
    edit::apply(&mut p, &Op::Set { layer: text, prop: pos, value: Value::Vec3([100.0, 100.0, 0.0]), t: 2.0 }).unwrap();
    assert_eq!(edit::keys(&p, text, pos), vec![0.0, 2.0]);
    let (_, _, animated, key_here) = prop(&edit::rows(&p, text, 2.0), "Position");
    assert!(animated && key_here);
    assert!(diff(&render(&p, 0.0), &render(&p, 2.0)) > 0.5, "the text moves between its keys");
    assert!(edit::layers(&p)[0].animated);
    // Removing the key at 2 s; then stopping the animation keeps the value.
    edit::apply(&mut p, &Op::Unkey { layer: text, prop: pos, t: 2.0 }).unwrap();
    assert_eq!(edit::keys(&p, text, pos), vec![0.0]);
    edit::apply(&mut p, &Op::Animate { layer: text, prop: pos, on: false, t: 0.0 }).unwrap();
    assert!(edit::keys(&p, text, pos).is_empty());

    // An expression on rotation turns the text over time.
    let (rot, _, _, _) = prop(&edit::rows(&p, text, 0.0), "Rotation");
    edit::apply(&mut p, &Op::Expr { layer: text, prop: rot, text: Some("time * 90".into()) }).unwrap();
    assert!(matches!(edit::rows(&p, text, 0.0).iter().find(|r| matches!(r, Row::Prop { uid, .. } if *uid == rot)), Some(Row::Prop { expr: Some(e), .. }) if e == "time * 90"));
    assert!(diff(&render(&p, 0.0), &render(&p, 1.0)) > 0.5, "the expression turns it");
    edit::apply(&mut p, &Op::Expr { layer: text, prop: rot, text: Some(" ".into()) }).unwrap();

    // An EffectCraft effect on the rectangle: listed, switched off, removed.
    let blur = edit::effect_list().into_iter().find(|(id, _, _)| id.contains("blur")).expect("a blur").0;
    let before = render(&p, 0.0);
    edit::apply(&mut p, &Op::Effect { layer: rect, effect: blur.into() }).unwrap();
    let fx = edit::rows(&p, rect, 0.0).into_iter().find_map(|r| match r {
        Row::Group { uid, removable: true, name, .. } if name.to_lowercase().contains("blur") => Some(uid),
        _ => None,
    });
    let fx = fx.expect("the effect's group");
    edit::apply(&mut p, &Op::Enable { layer: rect, group: fx, on: false }).unwrap();
    edit::apply(&mut p, &Op::Ungroup { layer: rect, group: fx }).unwrap();
    assert!(diff(&render(&p, 0.0), &before) < 0.01, "removing the effect puts the picture back");

    // Duplicate, hide, remove.
    let copy = edit::apply(&mut p, &Op::Duplicate { layer: rect }).unwrap().unwrap();
    assert_eq!(edit::layers(&p).len(), 3);
    assert_ne!(copy, rect);
    edit::apply(&mut p, &Op::Visible { layer: copy, on: false }).unwrap();
    assert!(!edit::layers(&p).iter().find(|l| l.id == copy).unwrap().visible);
    edit::apply(&mut p, &Op::Remove { layer: copy }).unwrap();
    edit::apply(&mut p, &Op::Remove { layer: rect }).unwrap();
    edit::apply(&mut p, &Op::Remove { layer: text }).unwrap();
    assert!(edit::layers(&p).is_empty());
    assert!(diff(&render(&p, 0.0), &blank) < 0.01);

    // Wrong values are refused.
    let t2 = edit::apply(&mut p, &Op::Add { kind: "text".into(), name: None, shape: None }).unwrap().unwrap();
    let (pos, _, _, _) = prop(&edit::rows(&p, t2, 0.0), "Position");
    assert!(edit::apply(&mut p, &Op::Set { layer: t2, prop: pos, value: Value::Scalar(1.0), t: 0.0 }).is_err());
    // Ops read as JSON (the control API's form).
    let op: Op = serde_json::from_value(serde_json::json!({ "op": "add", "kind": "solid" })).unwrap();
    for j in [serde_json::json!({ "op": "animate", "layer": 1, "prop": 2, "on": true, "t": 0 }), serde_json::json!({ "op": "set", "layer": 1, "prop": 2, "value": { "t": "Vec3", "v": [1.0, 2.0, 0.0] }, "t": 2 })] {
        serde_json::from_value::<Op>(j.clone()).unwrap_or_else(|e| panic!("{j}: {e}"));
    }
    assert!(edit::apply(&mut p, &op).unwrap().is_some());
}

#[test]
fn automation_targets_drive_properties() {
    let mut p = motion::new_project("Motion", 1280, 720, 30.0, 4.0);
    let text = edit::apply(&mut p, &Op::Add { kind: "text".into(), name: Some("Title".into()), shape: None }).unwrap().unwrap();
    let (pos, _, _, _) = prop(&edit::rows(&p, text, 0.0), "Position");
    let keys = edit::target_keys(&p, text, pos);
    assert_eq!(keys.iter().map(|k| k.1.as_str()).collect::<Vec<_>>(), vec!["Title > Position X", "Title > Position Y"]);
    // Position X spans the comp's width; the text sits in the middle.
    let (_, lo, hi, now) = edit::target_info(&p, &keys[0].0, 0.0).unwrap();
    assert_eq!((lo, hi), (0.0, 1280.0));
    assert!((now - 0.5).abs() < 0.01);
    let (op, _, _, _) = prop(&edit::rows(&p, text, 0.0), "Opacity");
    let (_, lo, hi, now) = edit::target_info(&p, &edit::target_key(text, op, 0), 0.0).unwrap();
    assert_eq!((lo, hi, now), (0.0, 100.0, 1.0));
    // A curve sets it, audio adds on top, and keys give way for the frame.
    let doc = motion::doc_of(&p, None);
    let at = |drives: &[(String, Option<f64>, f64)]| motion::doc_frame_driven("drive-test", &doc, drives, 0.0, 320, 180, &motion::NoMedia).unwrap().0;
    let plain = at(&[]);
    let left = at(&[(keys[0].0.clone(), Some(0.1), 0.0)]);
    let right = at(&[(keys[0].0.clone(), Some(0.1), 0.6)]);
    assert!(diff(&plain, &left) > 0.5 && diff(&left, &right) > 0.5, "the drives move the text");
    let gone = at(&[(edit::target_key(text, op, 0), Some(0.0), 0.0)]);
    assert!(diff(&gone, &render(&motion::new_project("Motion", 1280, 720, 30.0, 4.0), 0.0)) < 0.01, "opacity 0 hides it");
    let mut q = p.clone();
    edit::drive(&mut q, &keys[0].0, Some(0.25), 0.0, 0.0);
    assert!(edit::keys(&q, text, pos).is_empty());
    assert!(matches!(prop(&edit::rows(&q, text, 0.0), "Position").1, Value::Vec3(v) if (v[0] - 320.0).abs() < 1e-6));
}

#[test]
fn installed_fonts_draw() {
    // Text in an installed font draws in that font (EffectCraft's text needs the system scanned; it used to fall
    // back to its bundled Inter for every family).
    let fonts = motion::fonts();
    assert!(fonts.iter().any(|(f, _)| f == "Inter"), "the bundled fonts are listed");
    let Some((family, _)) = fonts.iter().find(|(f, _)| ["Impact", "Arial Black", "Courier New", "DejaVu Serif"].contains(&f.as_str())) else {
        eprintln!("no well-known installed font here: skipped");
        return;
    };
    let mut p = motion::new_project("Motion", 1280, 720, 30.0, 4.0);
    let text = edit::apply(&mut p, &Op::Add { kind: "text".into(), name: None, shape: None }).unwrap().unwrap();
    let (src, v, _, _) = prop(&edit::rows(&p, text, 0.0), "Source Text");
    let inter = render(&p, 0.0);
    let Value::Text(mut doc) = v else { panic!("source text") };
    doc.font = family.clone();
    edit::apply(&mut p, &Op::Set { layer: text, prop: src, value: Value::Text(doc), t: 0.0 }).unwrap();
    assert!(diff(&inter, &render(&p, 0.0)) > 0.3, "{family} draws differently from Inter");
}
