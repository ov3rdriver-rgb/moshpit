//! The project's parts and lookups (packages/project/src/model.ts) and the engine helpers the commands use
//! (graph.ts, timeline.ts), on the project as JSON.

use crate::js::*;
use engine::basemix::base_params;
use engine::params::resolve;
use model::ids::uid;
use serde_json::{Value, json};

pub fn base_default() -> Value {
    Value::Object(resolve(base_params(), &Obj::new()))
}

/// resolveParams(BASE_PARAMS, values).
pub fn base_of(values: Option<&Value>) -> Value {
    Value::Object(resolve(base_params(), values.and_then(Value::as_object).unwrap_or(&Obj::new())))
}

pub fn new_clip(start: f64, length: f64, sources: Value, kind: &str) -> Value {
    json!({ "id": uid("clip"), "kind": kind, "start": num(start), "length": num(length), "sources": sources, "base": base_default(), "chain": [] })
}

pub fn new_track(name: &str, clips: Vec<Value>) -> Value {
    json!({ "id": uid("trk"), "name": name, "blend": "normal", "opacity": 1, "mute": false, "solo": false, "clips": clips })
}

/// newComp(name, over): the defaults (with a fresh track, made even when `over` has tracks), then `over`.
pub fn new_comp(name: &str, over: Obj) -> Value {
    let mut c = json!({
        "id": uid("comp"), "name": name, "fps": 30, "frames": 1, "longSide": 1024, "aspect": "first image", "background": "transparent", "seed": 4417,
        "tracks": [new_track("Track 1", vec![])], "finalChain": [], "audio": [], "automation": [],
    });
    for (k, v) in over {
        set(&mut c, &k, v);
    }
    c
}

/// An effect instance with default params (makeInstance).
pub fn make_instance(kind: &str, params: &Obj) -> R<Value> {
    let fx = engine::still::make_instance(kind, params).ok_or_else(|| format!("Unknown effect: {kind}"))?;
    Ok(serde_json::to_value(fx).unwrap())
}

/// A still from a recipe: its background, base mix and chain (applyRecipe(defaultStill(), name)).
pub fn recipe(name: &str) -> R<(String, Value, Value)> {
    let s = engine::still::apply_recipe(&engine::still::Still::default(), name)?;
    Ok((s.background, Value::Object(s.clip.base), serde_json::to_value(s.clip.chain).unwrap()))
}

pub fn is_recipe(name: &str) -> bool {
    engine::still::recipes().iter().any(|(n, _)| *n == name)
}

/// A new project: one still comp with one clip running the default chain over `media`.
pub fn new_project(media: Vec<Value>) -> Value {
    let s = engine::still::apply_recipe(&engine::still::Still::default(), "Classic mosh").unwrap();
    let sources: Vec<Value> = media.iter().map(|m| json!({ "media": id(m) })).collect();
    let mut clip = new_clip(0.0, 1.0, Value::Array(sources), "mosh");
    set(&mut clip, "base", Value::Object(s.clip.base));
    set(&mut clip, "chain", serde_json::to_value(s.clip.chain).unwrap());
    let mut over = Obj::new();
    over.insert("seed".into(), num(s.seed));
    over.insert("longSide".into(), num(s.long_side));
    over.insert("aspect".into(), json!(s.aspect));
    over.insert("background".into(), json!(s.background));
    over.insert("tracks".into(), json!([new_track("Track 1", vec![clip])]));
    let comp = new_comp("Main", over);
    let main = id(&comp).to_string();
    json!({ "media": media, "comps": [comp], "tempo": { "bpm": 120, "offset": 0, "beatsPerBar": 4 }, "markers": [], "patterns": {}, "mainComp": main })
}

// ---------- lookups (indices into the project) ----------

pub fn comps(p: &Value) -> &Vec<Value> {
    arr(p, "comps")
}
pub fn comps_mut(p: &mut Value) -> &mut Vec<Value> {
    arr_mut(p, "comps")
}
pub fn media(p: &Value) -> &Vec<Value> {
    arr(p, "media")
}
pub fn find_media<'a>(p: &'a Value, mid: &str) -> Option<&'a Value> {
    media(p).iter().find(|m| is(m, "id", mid))
}

pub fn comp_ix(p: &Value, cid: &str) -> R<usize> {
    comps(p).iter().position(|c| is(c, "id", cid)).ok_or_else(|| format!("No comp {cid}."))
}
/// comp(p, id) for a JSON id argument (a missing one reads "undefined", as in TypeScript).
pub fn comp_arg(p: &Value, v: Option<&Value>) -> R<usize> {
    match v.and_then(Value::as_str) {
        Some(s) => comp_ix(p, s),
        None => fail(format!("No comp {}.", tpl(v))),
    }
}

/// A track by id: (comp, track).
pub fn locate_track(p: &Value, tid: &str) -> R<(usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        if let Some(ti) = arr(c, "tracks").iter().position(|t| is(t, "id", tid)) {
            return Ok((ci, ti));
        }
    }
    fail(format!("No track {tid}."))
}

/// A clip by id: (comp, track, clip).
pub fn locate_clip(p: &Value, kid: &str) -> R<(usize, usize, usize)> {
    for (ci, c) in comps(p).iter().enumerate() {
        for (ti, t) in arr(c, "tracks").iter().enumerate() {
            if let Some(ki) = arr(t, "clips").iter().position(|k| is(k, "id", kid)) {
                return Ok((ci, ti, ki));
            }
        }
    }
    fail(format!("No clip {kid}."))
}

pub fn track(p: &Value, c: usize, t: usize) -> &Value {
    &p["comps"][c]["tracks"][t]
}
pub fn track_mut(p: &mut Value, c: usize, t: usize) -> &mut Value {
    &mut p["comps"][c]["tracks"][t]
}
pub fn clip(p: &Value, c: usize, t: usize, k: usize) -> &Value {
    &p["comps"][c]["tracks"][t]["clips"][k]
}
pub fn clip_mut(p: &mut Value, c: usize, t: usize, k: usize) -> &mut Value {
    &mut p["comps"][c]["tracks"][t]["clips"][k]
}
pub fn clips_mut(p: &mut Value, c: usize, t: usize) -> &mut Vec<Value> {
    arr_mut(track_mut(p, c, t), "clips")
}

/// Where a graph lives: a clip's (comp, track, clip) or a comp's final graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphAt {
    pub comp: usize,
    pub clip: Option<(usize, usize)>,
}

impl GraphAt {
    pub fn ptr(&self) -> String {
        match self.clip {
            Some((t, k)) => format!("/comps/{}/tracks/{t}/clips/{k}/graph", self.comp),
            None => format!("/comps/{}/finalGraph", self.comp),
        }
    }
    /// The chain a linked stack runs: the clip's own, or the comp's final chain.
    pub fn owner_chain(&self) -> String {
        match self.clip {
            Some((t, k)) => format!("/comps/{}/tracks/{t}/clips/{k}/chain", self.comp),
            None => format!("/comps/{}/finalChain", self.comp),
        }
    }
}

/// Every graph in the project, in allGraphs' order.
pub fn all_graphs(p: &Value) -> Vec<GraphAt> {
    let mut out = vec![];
    for (ci, c) in comps(p).iter().enumerate() {
        if given(c, "finalGraph").is_some() {
            out.push(GraphAt { comp: ci, clip: None });
        }
        for (ti, t) in arr(c, "tracks").iter().enumerate() {
            for (ki, k) in arr(t, "clips").iter().enumerate() {
                if given(k, "graph").is_some() {
                    out.push(GraphAt { comp: ci, clip: Some((ti, ki)) });
                }
            }
        }
    }
    out
}

/// A graph node by id: its graph and its index.
pub fn locate_node(p: &Value, nid: &str) -> R<(GraphAt, usize)> {
    for g in all_graphs(p) {
        let graph = p.pointer(&g.ptr()).unwrap();
        if let Some(i) = arr(graph, "nodes").iter().position(|n| is(n, "id", nid)) {
            return Ok((g, i));
        }
    }
    fail(format!("No node {nid}."))
}

pub fn at<'a>(p: &'a Value, ptr: &str) -> &'a Value {
    p.pointer(ptr).unwrap_or(&Value::Null)
}
pub fn at_mut<'a>(p: &'a mut Value, ptr: &str) -> &'a mut Value {
    p.pointer_mut(ptr).expect("a path into the project")
}

/// Every effect chain in a comp (chainsOf), as paths: the final chain, the final graph's stacks, then each track's
/// insert and its clips' chains and graph stacks. Like the TypeScript, it gives every track an insert and every
/// stack a chain (`??= []`) as it goes.
fn chains_of(p: &mut Value, ci: usize) -> Vec<String> {
    let mut out = vec![format!("/comps/{ci}/finalChain")];
    let stacks = |p: &mut Value, gptr: &str, out: &mut Vec<String>| {
        let Some(g) = p.pointer_mut(gptr).filter(|g| g.is_object()) else { return };
        let n = arr(g, "nodes").len();
        for i in 0..n {
            let node = &mut g["nodes"][i];
            if is(node, "kind", "stack") {
                ensure_arr(node, "chain");
                out.push(format!("{gptr}/nodes/{i}/chain"));
            }
        }
    };
    stacks(p, &format!("/comps/{ci}/finalGraph"), &mut out);
    let nt = arr(&p["comps"][ci], "tracks").len();
    for ti in 0..nt {
        ensure_arr(track_mut(p, ci, ti), "chain");
        out.push(format!("/comps/{ci}/tracks/{ti}/chain"));
        let nk = arr(track(p, ci, ti), "clips").len();
        for ki in 0..nk {
            out.push(format!("/comps/{ci}/tracks/{ti}/clips/{ki}/chain"));
            stacks(p, &format!("/comps/{ci}/tracks/{ti}/clips/{ki}/graph"), &mut out);
        }
    }
    out
}

/// The chain an effect instance lives in (its path) and its index there.
pub fn locate_effect(p: &mut Value, fid: &str) -> R<(String, usize)> {
    for ci in 0..comps(p).len() {
        for ptr in chains_of(p, ci) {
            if let Some(i) = arr_at(p, &ptr).iter().position(|f| is(f, "id", fid)) {
                return Ok((ptr, i));
            }
        }
    }
    fail(format!("No effect {fid}."))
}

pub fn arr_at<'a>(p: &'a Value, ptr: &str) -> &'a Vec<Value> {
    static EMPTY: Vec<Value> = Vec::new();
    p.pointer(ptr).and_then(Value::as_array).unwrap_or(&EMPTY)
}
pub fn arr_at_mut<'a>(p: &'a mut Value, ptr: &str) -> &'a mut Vec<Value> {
    let v = at_mut(p, ptr);
    if !v.is_array() {
        *v = Value::Array(vec![]);
    }
    v.as_array_mut().unwrap()
}

/// A chain target (chainOf): a clip id, `track:<id>` (its insert), `final:<compId>` or `node:<id>` (a stack).
pub fn chain_of(p: &mut Value, target: &str) -> R<String> {
    if let Some(c) = target.strip_prefix("final:") {
        return Ok(format!("/comps/{}/finalChain", comp_ix(p, c)?));
    }
    if let Some(t) = target.strip_prefix("track:") {
        let (ci, ti) = locate_track(p, t)?;
        ensure_arr(track_mut(p, ci, ti), "chain");
        return Ok(format!("/comps/{ci}/tracks/{ti}/chain"));
    }
    if let Some(n) = target.strip_prefix("node:") {
        let (g, i) = locate_node(p, n)?;
        let nptr = format!("{}/nodes/{i}", g.ptr());
        let node = at_mut(p, &nptr);
        if !is(node, "kind", "stack") {
            return fail("Effects go in a Stack node.");
        }
        if tru(node, "linked") {
            return Ok(g.owner_chain());
        }
        ensure_arr(node, "chain");
        return Ok(format!("{nptr}/chain"));
    }
    let (c, t, k) = locate_clip(p, target)?;
    Ok(format!("/comps/{c}/tracks/{t}/clips/{k}/chain"))
}

// ---------- graph helpers (graph.ts) ----------

/// Ids feeding a node, by port (holes are unconnected ports).
pub fn inputs_of(g: &Value, nid: &str) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = vec![];
    for e in arr(g, "edges") {
        if is(e, "to", nid) {
            let port = f(e, "port");
            if port >= 0.0 && port.fract() == 0.0 {
                let i = port as usize;
                if out.len() <= i {
                    out.resize(i + 1, None);
                }
                out[i] = Some(s(e, "from").to_string());
            }
        }
    }
    out
}

/// A graph's own stacks' chains (linked stacks run the owner's chain).
pub fn graph_chains(g: &Value) -> Vec<&Vec<Value>> {
    arr(g, "nodes").iter().filter(|n| is(n, "kind", "stack") && !tru(n, "linked")).map(|n| arr(n, "chain")).collect()
}

/// Every effect chain a clip has: its own and its graph's stacks.
pub fn clip_chains(k: &Value) -> Vec<&Vec<Value>> {
    let mut out = vec![arr(k, "chain")];
    if let Some(g) = given(k, "graph") {
        out.extend(graph_chains(g));
    }
    out
}

/// Every effect instance in a comp (compEffects).
pub fn comp_effects(c: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = arr(c, "finalChain").iter().collect();
    if let Some(g) = given(c, "finalGraph") {
        out.extend(graph_chains(g).into_iter().flatten());
    }
    for t in arr(c, "tracks") {
        out.extend(arr(t, "chain").iter());
        for k in arr(t, "clips") {
            out.extend(clip_chains(k).into_iter().flatten());
        }
    }
    out
}

/// A graph's source nodes' sources (the composite left out).
pub fn graph_sources(g: &Value) -> Vec<&Value> {
    arr(g, "nodes").iter().filter(|n| is(n, "kind", "source")).filter_map(|n| given(n, "source")).filter(|s| !has(s, "composite")).collect()
}

/// A clip's sources and its graph's (sourcesOf).
pub fn sources_of(k: &Value) -> Vec<&Value> {
    let mut out: Vec<&Value> = arr(k, "sources").iter().collect();
    if let Some(g) = given(k, "graph") {
        out.extend(graph_sources(g));
    }
    out
}

pub fn fixed_ports(kind: &str) -> Option<usize> {
    match kind {
        "source" => Some(0),
        "blend" | "key" => Some(2),
        "delay" | "output" => Some(1),
        _ => None,
    }
}

/// True if adding from → to would make a cycle.
pub fn would_loop(g: &Value, from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![from.to_string()];
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if !seen.insert(n.clone()) {
            continue;
        }
        for e in arr(g, "edges") {
            if is(e, "to", &n) {
                stack.push(s(e, "from").to_string());
            }
        }
    }
    false
}

/// The default graph: the owner's sources and base mix → its chain → output, all linked.
pub fn linked_graph() -> Value {
    let (m, st, o) = (uid("node"), uid("node"), uid("node"));
    json!({
        "nodes": [
            { "id": m, "kind": "mix", "linked": true, "x": 0, "y": 0 },
            { "id": st, "kind": "stack", "linked": true, "x": 240, "y": 0 },
            { "id": o, "kind": "output", "x": 480, "y": 0 },
        ],
        "edges": [{ "from": m, "to": st, "port": 0 }, { "from": st, "to": o, "port": 0 }],
    })
}

/// True when a graph adds nothing: only its linked nodes in their default line.
pub fn is_plain_link(g: &Value) -> bool {
    let nodes = arr(g, "nodes");
    if nodes.iter().any(|n| !(tru(n, "linked") || is(n, "kind", "output"))) {
        return false;
    }
    let find = |k: &str| nodes.iter().find(|n| is(n, "kind", k));
    let (mix, stack, out) = (find("mix"), find("stack"), find("output"));
    let (Some(stack), Some(out)) = (stack, out) else { return false };
    if inputs_of(g, id(out)).first().cloned().flatten().as_deref() != Some(id(stack)) {
        return false;
    }
    let ins = inputs_of(g, id(stack));
    let edges = arr(g, "edges").len();
    match mix {
        Some(m) => ins.first().cloned().flatten().as_deref() == Some(id(m)) && ins.len() == 1 && edges == 2,
        None => ins.is_empty() && edges == 1,
    }
}

/// The reverse of a self-contained graph (sources → one mix → one stack → output), if it still has that shape.
pub fn as_stack(g: &Value) -> Option<(Value, Value, Value)> {
    let nodes = arr(g, "nodes");
    let kinds = |k: &str| nodes.iter().filter(|n| is(n, "kind", k)).collect::<Vec<_>>();
    let (mixes, stacks, outs) = (kinds("mix"), kinds("stack"), kinds("output"));
    if mixes.len() != 1 || stacks.len() != 1 || outs.len() != 1 {
        return None;
    }
    if nodes.iter().any(|n| !["source", "mix", "stack", "output"].contains(&s(n, "kind"))) {
        return None;
    }
    let (mix, stack, out) = (mixes[0], stacks[0], outs[0]);
    let (mix_in, stack_in) = (inputs_of(g, id(mix)), inputs_of(g, id(stack)));
    if inputs_of(g, id(out)).first().cloned().flatten().as_deref() != Some(id(stack)) || stack_in.first().cloned().flatten().as_deref() != Some(id(mix)) {
        return None;
    }
    let src_ids: Vec<&str> = kinds("source").iter().map(|n| id(n)).collect();
    // Array.some skips holes; a hole in the mix's inputs never fails the check, as in TypeScript.
    if mix_in.len() != src_ids.len() || mix_in.iter().flatten().any(|i| i.is_empty() || !src_ids.contains(&i.as_str())) {
        return None;
    }
    if stack_in.iter().skip(1).enumerate().any(|(i, x)| x.is_some() && *x != mix_in.get(i).cloned().flatten()) || arr(g, "edges").len() != mix_in.len() * 2 + 2 {
        return None;
    }
    let sources: Vec<Value> = mix_in.iter().map(|i| i.as_ref().and_then(|i| nodes.iter().find(|n| id(n) == i)).and_then(|n| given(n, "source")).cloned().unwrap_or(Value::Null)).collect();
    if sources.iter().any(|s| has(s, "composite")) {
        return None;
    }
    Some((Value::Array(sources), given(mix, "base").cloned().unwrap_or_else(base_default), given(stack, "chain").cloned().unwrap_or(json!([]))))
}

// ---------- timeline helpers (timeline.ts) ----------

/// True when `comp` uses `target` anywhere below it (or is it).
pub fn comp_depends_on(p: &Value, comp: &str, target: &str, seen: &mut std::collections::HashSet<String>) -> bool {
    if comp == target {
        return true;
    }
    if !seen.insert(comp.to_string()) {
        return false;
    }
    let Some(c) = comps(p).iter().find(|c| is(c, "id", comp)) else { return false };
    arr(c, "tracks").iter().any(|tr| {
        arr(tr, "clips").iter().any(|cl| sources_of(cl).iter().any(|x| has(x, "comp") && comp_depends_on(p, s(x, "comp"), target, seen)))
    })
}

pub fn depends(p: &Value, comp: &str, target: &str) -> bool {
    comp_depends_on(p, comp, target, &mut Default::default())
}

fn source_size(p: &Value, src: &Value, depth: usize) -> Option<(usize, usize)> {
    if has(src, "below") {
        return None;
    }
    if has(src, "media") {
        let m = find_media(p, s(src, "media"))?;
        return (f(m, "width") > 0.0).then(|| (f(m, "width") as usize, f(m, "height") as usize));
    }
    let c = comps(p).iter().find(|c| is(c, "id", s(src, "comp")))?;
    (depth < 8).then(|| comp_size(p, c, f(c, "longSide"), depth + 1))
}

/// A comp's output size at a long side ("first image" takes the first source of the earliest clip).
pub fn comp_size(p: &Value, comp: &Value, long_side: f64, depth: usize) -> (usize, usize) {
    let mut first = None;
    if is(comp, "aspect", "first image") {
        let mut clips: Vec<&Value> = arr(comp, "tracks").iter().flat_map(|t| arr(t, "clips")).collect();
        clips.sort_by(|a, b| f(a, "start").partial_cmp(&f(b, "start")).unwrap_or(std::cmp::Ordering::Equal));
        for c in clips {
            if let Some(sz) = sources_of(c).into_iter().find(|x| !has(x, "below")).and_then(|s0| source_size(p, s0, depth)) {
                first = Some(sz);
                break;
            }
        }
    }
    engine::pipeline::frame_size(long_side, s(comp, "aspect"), first)
}
