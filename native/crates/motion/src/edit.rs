//! Editing a motion comp from the rack: its main composition's layers (add, remove, duplicate, rename, reorder,
//! show/hide) and each layer's property tree as rows to draw (values at a time, keyframes, expressions), and the
//! operations the rack's controls make. Pure functions over EffectCraft's project model: the app parses the
//! document, applies an [`Op`], and writes the document back with `media.motion` (one undo step).

use crate::main_comp;
use effectcraft_color::Label;
use effectcraft_keyframe::{Justify, TextDoc, Value};
use effectcraft_project::build::{self, Ids};
use effectcraft_project::{GroupKind, ItemKind, Layer, LayerId, LayerSource, Node, ParamUi, Project, PropGroup, Solid};
use effectcraft_time::Tick;
use serde::Deserialize;

/// A layer as the rack lists it (top of the stack first).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerRow {
    pub id: u64,
    pub name: String,
    /// text, shape, solid, null, footage, comp, camera, light, 3d
    pub kind: &'static str,
    pub visible: bool,
    /// Some property of it has keyframes.
    pub animated: bool,
}

/// One row of a layer's property tree, as the rack draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Group {
        uid: u64,
        name: String,
        depth: usize,
        /// An effect or a shape group: it can be switched off and deleted.
        removable: bool,
        enabled: bool,
    },
    Prop {
        uid: u64,
        name: String,
        depth: usize,
        /// The value at the time asked for (keyframes evaluated, no expression).
        value: Value,
        ui: ParamUi,
        /// Dimensions shown (2 for a 2D layer's position).
        dims: usize,
        animated: bool,
        /// A key sits at the time asked for.
        key_here: bool,
        expr: Option<String>,
        /// Can't be keyframed.
        fixed: bool,
    },
}

/// What the rack's controls do.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// A new layer on top: text, shape (rectangle, ellipse, star or polygon), solid or null.
    Add {
        kind: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        shape: Option<String>,
    },
    Remove { layer: u64 },
    Duplicate { layer: u64 },
    Rename { layer: u64, name: String },
    Visible { layer: u64, on: bool },
    /// Move a layer to `to` (0: the top).
    Move { layer: u64, to: usize },
    /// A property's value at `t` seconds (a key there when it's animated); values are EffectCraft's JSON, e.g.
    /// `{"t": "Vec3", "v": [960, 540, 0]}`.
    Set {
        layer: u64,
        prop: u64,
        value: Value,
        #[serde(default)]
        t: f64,
    },
    /// The stopwatch: on puts a key at `t` with the value there; off keeps the value at `t`.
    Animate { layer: u64, prop: u64, on: bool, #[serde(default)] t: f64 },
    /// The key at `t` goes (the stopwatch goes off with the last one).
    Unkey { layer: u64, prop: u64, t: f64 },
    /// An expression (empty or none: removed).
    Expr { layer: u64, prop: u64, #[serde(default)] text: Option<String> },
    /// One of EffectCraft's effects onto a layer.
    Effect { layer: u64, effect: String },
    /// A shape (rectangle, ellipse, star, polygon) with a fill and a stroke, into a shape layer.
    Shape { layer: u64, shape: String },
    /// An effect or a shape group, switched on or off.
    Enable { layer: u64, group: u64, on: bool },
    /// An effect or a shape group, deleted.
    Ungroup { layer: u64, group: u64 },
}

fn kind_of(s: &LayerSource) -> &'static str {
    match s {
        LayerSource::Text => "text",
        LayerSource::Shape => "shape",
        LayerSource::Solid { .. } => "solid",
        LayerSource::Null => "null",
        LayerSource::Footage { .. } => "footage",
        LayerSource::Comp { .. } => "comp",
        LayerSource::Camera => "camera",
        LayerSource::Light { .. } => "light",
        _ => "3d",
    }
}

fn tick(t: f64) -> Tick {
    Tick::from_seconds_f64(t.max(0.0))
}

/// The main composition's layers, top first.
pub fn layers(p: &Project) -> Vec<LayerRow> {
    let Some(c) = main_comp(p).and_then(|id| p.comp(id)) else { return vec![] };
    c.layers.iter().map(|l| LayerRow { id: l.id.0, name: l.name.clone(), kind: kind_of(&l.source), visible: l.switches.video, animated: l.props.any_animated() }).collect()
}

fn layer<'a>(p: &'a Project, id: u64) -> Option<&'a Layer> {
    p.comp(main_comp(p)?)?.layers.iter().find(|l| l.id.0 == id)
}

/// A layer's property rows at `t` seconds: transform, text, shape contents and effects (masks and internal data
/// left out, 3D-only properties on 2D layers too).
pub fn rows(p: &Project, id: u64, t: f64) -> Vec<Row> {
    let Some(l) = layer(p, id) else { return vec![] };
    let three_d = l.switches.three_d;
    let at = tick(t);
    let mut out = vec![];
    fn walk(g: &PropGroup, depth: usize, three_d: bool, at: Tick, out: &mut Vec<Row>) {
        for n in &g.children {
            match n {
                Node::Group(sub) => {
                    if matches!(sub.match_id.as_str(), "masks" | "audio" | "animators" | "pathOptions" | "moreOptions" | "materialOptions") {
                        continue;
                    }
                    let start = out.len();
                    let removable = matches!(sub.kind, GroupKind::Effect { .. }) || (sub.kind == GroupKind::Indexed && sub.match_id == "group");
                    out.push(Row::Group { uid: sub.uid, name: sub.name.clone(), depth, removable, enabled: sub.enabled });
                    walk(sub, depth + 1, three_d, at, out);
                    // An empty group (no effects yet, no shapes yet) still shows, so it can be added to.
                    let _ = start;
                }
                Node::Prop(q) => {
                    if q.ui == ParamUi::Hidden || (q.three_d_only && !three_d) || (q.two_d_only && three_d) {
                        continue;
                    }
                    let dims = if q.shown_dims > 0 { q.shown_dims as usize } else if three_d { 3 } else { 2 };
                    out.push(Row::Prop {
                        uid: q.uid,
                        name: q.name.clone(),
                        depth,
                        value: q.value_at(at),
                        ui: q.ui.clone(),
                        dims,
                        animated: q.is_animated(),
                        key_here: q.keys.iter().any(|k| k.time == at),
                        expr: q.expr.as_ref().filter(|e| e.enabled).map(|e| e.text.clone()),
                        fixed: q.static_only,
                    });
                }
            }
        }
    }
    walk(&l.props, 0, three_d, at, &mut out);
    out
}

/// The times (seconds) of a property's keys, in order.
pub fn keys(p: &Project, id: u64, prop: u64) -> Vec<f64> {
    layer(p, id).and_then(|l| l.props.find(prop)).map(|q| q.keys.iter().map(|k| k.time.seconds()).collect()).unwrap_or_default()
}

// ---------- automation targets ----------

/// The automation key of one component of a property (`dim`: x, y, z or r, g, b, a; 0 for a single number).
pub fn target_key(layer: u64, prop: u64, dim: usize) -> String {
    format!("mo:{layer}:{prop}:{dim}")
}

fn parse_key(key: &str) -> Option<(u64, u64, usize)> {
    let mut it = key.strip_prefix("mo:")?.split(':');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// What an automation key drives: its label ("Title > Position X"), the range 0–1 maps across, and the value now
/// (at `t` seconds, normalised). Ranges: position and anchor across the comp, scale 0–400%, opacity and percents
/// 0–100, angles 0–360°, colours 0–1, a slider its slider range, popups their options, other numbers from 0 to
/// twice their value (100 at least).
pub fn target_info(p: &Project, key: &str, t: f64) -> Option<(String, f64, f64, f64)> {
    let (lid, pid, dim) = parse_key(key)?;
    let c = p.comp(main_comp(p)?)?;
    let l = c.layers.iter().find(|l| l.id.0 == lid)?;
    let q = l.props.find(pid)?;
    let v = q.value_at(tick(t));
    let comps = v.components();
    let now = *comps.get(dim)?;
    let axis = ["X", "Y", "Z"];
    let (part, lo, hi) = match (&v, &q.ui) {
        (Value::Color(_), _) => (["Red", "Green", "Blue", "Alpha"][dim.min(3)].to_string(), 0.0, 1.0),
        (Value::Bool(_), _) => (String::new(), 0.0, 1.0),
        (Value::Enum(_), ParamUi::Popup { options }) => (String::new(), 0.0, options.len().saturating_sub(1) as f64),
        (_, ParamUi::Slider { slider_min, slider_max, .. }) => (String::new(), *slider_min, *slider_max),
        _ => {
            let part = if comps.len() > 1 { axis.get(dim).copied().unwrap_or("").to_string() } else { String::new() };
            let (cw, ch) = (c.width as f64, c.height as f64);
            match (q.match_id.as_str(), &q.ui) {
                ("position" | "anchor" | "poi", _) => (part, if dim == 2 { -1000.0 } else { 0.0 }, [cw, ch, 1000.0][dim.min(2)]),
                ("scale", _) => (part, 0.0, 400.0),
                ("opacity", _) | (_, ParamUi::Percent) => (part, 0.0, 100.0),
                (_, ParamUi::Angle) => (part, 0.0, 360.0),
                _ => (part, now.min(0.0) * 2.0, (now.abs() * 2.0).max(100.0)),
            }
        }
    };
    let label = format!("{} > {}{}", l.name, q.name, if part.is_empty() { String::new() } else { format!(" {part}") });
    let span = if hi - lo != 0.0 { hi - lo } else { 1.0 };
    Some((label, lo, hi, ((now - lo) / span).clamp(0.0, 1.0)))
}

/// Drive a property's component for one frame (`t` seconds): `set` (0–1, a curve) replaces its value there, `add`
/// (an audio follower) is added on top, both across the range of [`target_info`]; its keys give way for the frame
/// (its expression still applies).
pub fn drive(p: &mut Project, key: &str, set: Option<f64>, add: f64, t: f64) {
    let Some((_, lo, hi, now)) = target_info(p, key, t) else { return };
    let Some((lid, pid, dim)) = parse_key(key) else { return };
    let Some(cid) = main_comp(p) else { return };
    let Some(q) = p.comp_mut(cid).and_then(|c| c.layers.find_mut(|l| l.id.0 == lid)).and_then(|l| l.props.find_mut(pid)) else { return };
    let u = (set.unwrap_or(now) + add).clamp(0.0, 1.0);
    let x = lo + u * (hi - lo);
    let mut v = q.value_at(tick(t));
    match &mut v {
        Value::Scalar(s) => *s = x,
        Value::Vec2(a) => a[dim.min(1)] = x,
        Value::Vec3(a) => a[dim.min(2)] = x,
        Value::Color(a) => a[dim.min(3)] = x,
        Value::Bool(b) => *b = u >= 0.5,
        Value::Enum(i) => *i = x.round().max(0.0) as u32,
        _ => return,
    }
    q.keys.clear();
    q.value = v;
}

/// The keys a property's components can be automated by, with their labels (numbers only).
pub fn target_keys(p: &Project, layer: u64, prop: u64) -> Vec<(String, String)> {
    let n = layer_of(p, layer).and_then(|l| l.props.find(prop)).map_or(0, |q| match q.value {
        Value::Scalar(_) | Value::Bool(_) | Value::Enum(_) => 1,
        Value::Vec2(_) => 2,
        Value::Vec3(_) => if q.shown_dims > 0 { q.shown_dims as usize } else if layer_of(p, layer).is_some_and(|l| l.switches.three_d) { 3 } else { 2 },
        Value::Color(_) => 3,
        _ => 0,
    });
    (0..n).filter_map(|d| {
        let k = target_key(layer, prop, d);
        target_info(p, &k, 0.0).map(|(label, ..)| (k, label))
    }).collect()
}

fn layer_of(p: &Project, id: u64) -> Option<&Layer> {
    layer(p, id)
}

/// The effects EffectCraft has, as (id, name, category), by category then name.
pub fn effect_list() -> Vec<(&'static str, &'static str, &'static str)> {
    effectcraft_effects::registry().iter().map(|s| (s.id, s.name, s.category)).collect()
}

fn next_name(p: &Project, base: &str) -> String {
    let names: Vec<String> = layers(p).into_iter().map(|l| l.name).collect();
    if !names.iter().any(|n| n == base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base} {i}")).find(|n| !names.contains(n)).unwrap()
}

fn shape_group(p: &mut Project, shape: &str, cw: f64, ch: f64) -> Result<PropGroup, String> {
    let mut ids = Ids(&mut p.next_id);
    let s = cw.min(ch) * 0.4;
    let prim = match shape {
        "rectangle" => build::shape_rect(&mut ids, [s * 1.4, s], [0.0, 0.0], 0.0),
        "ellipse" => build::shape_ellipse(&mut ids, [s, s], [0.0, 0.0]),
        "star" => build::shape_star(&mut ids, true, 5.0, [0.0, 0.0], s / 2.0, s / 4.5),
        "polygon" => build::shape_star(&mut ids, false, 6.0, [0.0, 0.0], s / 2.0, s / 4.5),
        other => return Err(format!("no shape {other} (rectangle, ellipse, star, polygon)")),
    };
    let fill = build::shape_fill(&mut ids, [1.0, 1.0, 1.0, 1.0]);
    let stroke = build::shape_stroke(&mut ids, [1.0, 0.25, 0.55, 1.0], 0.0);
    let name = format!("{}{}", shape[..1].to_uppercase(), &shape[1..]);
    Ok(build::shape_group(&mut ids, &name, vec![prim, stroke, fill]))
}

/// Apply one of the rack's operations; a new layer's id comes back.
pub fn apply(p: &mut Project, op: &Op) -> Result<Option<u64>, String> {
    let cid = main_comp(p).ok_or("the motion comp has no composition")?;
    let comp = p.comp(cid).ok_or("the composition went missing")?.clone();
    let (cw, ch) = (comp.width as f64, comp.height as f64);
    let find = |p: &mut Project, id: u64| -> Result<usize, String> {
        p.comp(cid).and_then(|c| c.layers.iter().position(|l| l.id.0 == id)).ok_or_else(|| format!("no layer {id}"))
    };
    match op {
        Op::Add { kind, name, shape } => {
            let base = name.clone().unwrap_or_else(|| match kind.as_str() {
                "text" => "Text".into(),
                "shape" => "Shape".into(),
                "solid" => "Solid".into(),
                _ => "Null".into(),
            });
            let name = next_name(p, &base);
            let mut l = match kind.as_str() {
                "text" => {
                    let mut l = build::layer(p, &comp, &name, LayerSource::Text, (comp.width, comp.height), None);
                    let doc = TextDoc { text: "TEXT".into(), size: (ch * 0.18).round(), fill: [1.0, 1.0, 1.0, 1.0], justify: Justify::Center, ..Default::default() };
                    l.props.prop_mut("text/sourceText").ok_or("no source text")?.value = Value::Text(Box::new(doc));
                    // The baseline sits a third of the size below the centre, so the text looks centred.
                    l.props.prop_mut("transform/position").ok_or("no position")?.value = Value::Vec3([cw / 2.0, ch / 2.0 + ch * 0.06, 0.0]);
                    l
                }
                "shape" => {
                    let mut l = build::layer(p, &comp, &name, LayerSource::Shape, (comp.width, comp.height), None);
                    let g = shape_group(p, shape.as_deref().unwrap_or("rectangle"), cw, ch)?;
                    l.props.sub_mut("contents").ok_or("no contents")?.children.push(g.into());
                    l
                }
                "solid" => {
                    let item = p.add_item(&name, Label::default(), None, ItemKind::Solid(Solid { color: [0.9, 0.2, 0.45], width: comp.width, height: comp.height, pixel_aspect: 1.0 }));
                    build::layer(p, &comp, &name, LayerSource::Solid { item }, (comp.width, comp.height), None)
                }
                "null" => build::layer(p, &comp, &name, LayerSource::Null, (100, 100), None),
                other => return Err(format!("no layer kind {other} (text, shape, solid, null)")),
            };
            l.in_point = Tick(0);
            l.out_point = comp.duration;
            let id = l.id.0;
            p.comp_mut(cid).ok_or("the composition went missing")?.layers.insert(0, l);
            Ok(Some(id))
        }
        Op::Remove { layer } => {
            let i = find(p, *layer)?;
            let c = p.comp_mut(cid).unwrap();
            c.layers.remove(i);
            // Children of the removed layer stay where they are on screen only approximately: unparented.
            for l in c.layers.iter_mut_where(|l| l.parent == Some(LayerId(*layer))) {
                l.parent = None;
            }
            Ok(None)
        }
        Op::Duplicate { layer } => {
            let i = find(p, *layer)?;
            let mut l = p.comp(cid).unwrap().layers.get(i).unwrap().clone();
            l.id = LayerId(p.alloc());
            l.props.reassign_uids(&mut p.next_id);
            l.name = next_name(p, &l.name);
            let id = l.id.0;
            p.comp_mut(cid).unwrap().layers.insert(i, l);
            Ok(Some(id))
        }
        Op::Rename { layer, name } => {
            let i = find(p, *layer)?;
            p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().name = name.clone();
            Ok(None)
        }
        Op::Visible { layer, on } => {
            let i = find(p, *layer)?;
            p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().switches.video = *on;
            Ok(None)
        }
        Op::Move { layer, to } => {
            let i = find(p, *layer)?;
            let c = p.comp_mut(cid).unwrap();
            let l = c.layers.remove(i);
            let to = (*to).min(c.layers.len());
            c.layers.insert(to, l);
            Ok(None)
        }
        Op::Set { layer, prop, value, t } => {
            let i = find(p, *layer)?;
            let q = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props.find_mut(*prop).ok_or("no such property")?;
            if std::mem::discriminant(&q.value) != std::mem::discriminant(value) {
                return Err(format!("{} takes another kind of value", q.name));
            }
            q.set_value_at(tick(*t), value.clone());
            Ok(None)
        }
        Op::Animate { layer, prop, on, t } => {
            let i = find(p, *layer)?;
            let q = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props.find_mut(*prop).ok_or("no such property")?;
            if q.static_only {
                return Err(format!("{} can't be keyframed", q.name));
            }
            if *on && q.is_animated() {
                // Already animated: a key at t with the value there.
                let v = q.value_at(tick(*t));
                q.keys.retain(|k| k.time != tick(*t));
                q.set_animated(true, tick(*t));
                q.set_value_at(tick(*t), v);
            } else {
                q.set_animated(*on, tick(*t));
            }
            Ok(None)
        }
        Op::Unkey { layer, prop, t } => {
            let i = find(p, *layer)?;
            let q = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props.find_mut(*prop).ok_or("no such property")?;
            let at = tick(*t);
            if q.keys.len() == 1 && q.keys[0].time == at {
                q.set_animated(false, at);
            } else {
                q.keys.retain(|k| k.time != at);
            }
            Ok(None)
        }
        Op::Expr { layer, prop, text } => {
            let i = find(p, *layer)?;
            let q = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props.find_mut(*prop).ok_or("no such property")?;
            q.expr = text.as_ref().filter(|t| !t.trim().is_empty()).map(|t| effectcraft_project::Expression { text: t.clone(), enabled: true });
            Ok(None)
        }
        Op::Effect { layer, effect } => {
            let spec = effectcraft_effects::find(effect).ok_or_else(|| format!("no effect {effect}"))?;
            let i = find(p, *layer)?;
            let count = p.comp(cid).unwrap().layers.get(i).unwrap().props.sub("effects").map_or(0, |g| g.children.iter().filter(|n| n.name().starts_with(spec.name)).count());
            let name = if count > 0 { format!("{} {}", spec.name, count + 1) } else { spec.name.to_string() };
            let g = effectcraft_effects::instantiate(spec, &mut Ids(&mut p.next_id), &name, [cw, ch]);
            let l = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap();
            l.props.sub_mut("effects").ok_or("this layer takes no effects")?.children.push(g.into());
            Ok(None)
        }
        Op::Shape { layer, shape } => {
            let i = find(p, *layer)?;
            let g = shape_group(p, shape, cw, ch)?;
            let l = p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap();
            l.props.sub_mut("contents").ok_or("only shape layers take shapes")?.children.push(g.into());
            Ok(None)
        }
        Op::Enable { layer, group, on } => {
            let i = find(p, *layer)?;
            p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props.find_group_mut(*group).ok_or("no such group")?.enabled = *on;
            Ok(None)
        }
        Op::Ungroup { layer, group } => {
            let i = find(p, *layer)?;
            let props = &mut p.comp_mut(cid).unwrap().layers.get_mut(i).unwrap().props;
            let parent = props.parent_of_mut(*group).ok_or("no such group")?;
            parent.children.retain(|n| n.uid() != *group);
            Ok(None)
        }
    }
}
