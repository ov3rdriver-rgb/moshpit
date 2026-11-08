//! graphs.ts: turn a clip (or a comp's final chain) into a node graph and back, and edit graphs.

use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

pub const NODE_KINDS: [&str; 7] = ["source", "mix", "stack", "blend", "key", "delay", "output"];
pub const KEY_MODES: [&str; 4] = ["alpha", "luma", "inverse alpha", "inverse luma"];
pub const NODE_BLENDS: [&str; 10] = ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"];
const SET: &str = "{source?, blend?, opacity?, key?, frames?}";

/// The graph a target names (a clip id, or final:<compId>), as its path.
fn graph_of(p: &Value, target: &str) -> R<String> {
    if let Some(c) = target.strip_prefix("final:") {
        let ci = comp_ix(p, c)?;
        if given(&comps(p)[ci], "finalGraph").is_none() {
            return fail("That comp has no final graph.");
        }
        return Ok(format!("/comps/{ci}/finalGraph"));
    }
    let (c, t, k) = locate_clip(p, target)?;
    if given(clip(p, c, t, k), "graph").is_none() {
        return fail("That clip is not a graph. Use clip.toGraph first.");
    }
    Ok(format!("/comps/{c}/tracks/{t}/clips/{k}/graph"))
}

/// The final chain's default graph: the composite → the final chain (linked) → output.
fn final_graph() -> Value {
    let (src, st, out) = (uid("node"), uid("node"), uid("node"));
    json!({
        "nodes": [
            { "id": src, "kind": "source", "x": 0, "y": 0, "source": { "composite": true } },
            { "id": st, "kind": "stack", "linked": true, "x": 240, "y": 0 },
            { "id": out, "kind": "output", "x": 480, "y": 0 },
        ],
        "edges": [{ "from": src, "to": st, "port": 0 }, { "from": st, "to": out, "port": 0 }],
    })
}

fn apply_set(p: &Value, n: &mut Value, o: &Value) -> R<()> {
    if let Some(src) = o.get("source") {
        if !is(n, "kind", "source") {
            return fail("Only source nodes have a source.");
        }
        if has(src, "media") && !media(p).iter().any(|m| m["id"] == src["media"]) {
            return fail(format!("No media {}.", tpl(src.get("media"))));
        }
        if has(src, "comp") {
            comp_arg(p, src.get("comp"))?;
        }
        set(n, "source", src.clone());
    }
    if let Some(b) = o.get("blend") {
        if !b.as_str().is_some_and(|x| NODE_BLENDS.contains(&x)) {
            return fail(format!("Unknown blend {}.", tpl(Some(b))));
        }
        set(n, "blend", b.clone());
    }
    if o.get("opacity").is_some() {
        set(n, "opacity", num(clamp(js_number(o.get("opacity")), 0.0, 1.0)));
    }
    if let Some(k) = o.get("key") {
        if !k.as_str().is_some_and(|x| KEY_MODES.contains(&x)) {
            return fail(format!("Unknown key mode {}.", tpl(Some(k))));
        }
        set(n, "key", k.clone());
    }
    if o.get("frames").is_some() {
        set(n, "frames", num(clamp(round(js_number(o.get("frames"))), 0.0, 240.0)));
    }
    Ok(())
}

/// A stack's chain path: its own, or (linked) the clip's chain or the comp's final chain.
fn chain_of_node(p: &mut Value, g: &GraphAt, i: usize) -> String {
    let nptr = format!("{}/nodes/{i}", g.ptr());
    let n = at_mut(p, &nptr);
    if tru(n, "linked") {
        return g.owner_chain();
    }
    ensure_arr(n, "chain");
    format!("{nptr}/chain")
}

fn set_chain_of(p: &mut Value, g: &GraphAt, i: usize, chain: Vec<Value>) {
    let nptr = format!("{}/nodes/{i}", g.ptr());
    if !tru(at(p, &nptr), "linked") {
        set(at_mut(p, &nptr), "chain", Value::Array(chain));
    } else {
        *at_mut(p, &g.owner_chain()) = Value::Array(chain);
    }
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "clip.toGraph",
        "Give a clip a node graph. The clip keeps its sources, base mix and chain (the rack edits them as usual); the graph starts as two linked nodes that read them, ready for extra nodes around them.",
        vec![str_("clip", "Clip id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            if !tru(clip, "graph") {
                set(clip, "graph", linked_graph());
            }
            Ok(None)
        },
    );
    r.def(
        "clip.toStack",
        "Remove a clip's node graph, when it adds nothing (only its linked nodes in a line). Graphs from before linked nodes turn back into a plain clip.",
        vec![str_("clip", "Clip id")],
        |p, a| {
            let (c, t, k) = locate_clip(p, s(a, "clip"))?;
            let clip = clip_mut(p, c, t, k);
            let Some(g) = given(clip, "graph").filter(|g| truthy(Some(g))).cloned() else { return Ok(None) };
            if is_plain_link(&g) {
                del(clip, "graph");
                return Ok(None);
            }
            let Some((sources, base, chain)) = as_stack(&g) else {
                return fail("This graph has extra nodes (branches, blends, keys, delays or stacks): remove them first, or keep the graph.");
            };
            let mix = arr(&g, "nodes").iter().find(|n| is(n, "kind", "mix")).cloned();
            set(clip, "kind", json!("mosh"));
            set(clip, "sources", sources);
            set(clip, "base", base);
            set(clip, "chain", chain);
            if let Some(anim) = mix.as_ref().and_then(|m| given(m, "baseAnim")).filter(|x| truthy(Some(x))) {
                set(clip, "baseAnim", anim.clone());
            }
            del(clip, "graph");
            Ok(None)
        },
    );
    r.def(
        "final.toGraph",
        "Give a comp's final chain a node graph: the composite → the final chain (linked, still edited in the rack) → output.",
        vec![str_("comp", "Comp id")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let c = &mut comps_mut(p)[ci];
            if !tru(c, "finalGraph") {
                set(c, "finalGraph", final_graph());
            }
            Ok(None)
        },
    );
    r.def(
        "final.toStack",
        "Remove a comp's final graph when it adds nothing (the composite → the linked chain → output).",
        vec![str_("comp", "Comp id")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let c = &mut comps_mut(p)[ci];
            let Some(g) = given(c, "finalGraph").filter(|g| truthy(Some(g))).cloned() else { return Ok(None) };
            let nodes = arr(&g, "nodes");
            let stacks: Vec<&Value> = nodes.iter().filter(|n| is(n, "kind", "stack")).collect();
            if nodes.len() != 3 || stacks.len() != 1 {
                return fail("This final graph has extra nodes: remove them first, or keep the graph.");
            }
            if !tru(stacks[0], "linked") {
                set(c, "finalChain", given(stacks[0], "chain").cloned().unwrap_or(json!([])));
            }
            del(c, "finalGraph");
            Ok(None)
        },
    );
    let kinds: Vec<&str> = NODE_KINDS.iter().copied().filter(|k| *k != "output").collect();
    r.def(
        "node.add",
        "Add a node to a graph. Returns the node id.",
        vec![
            str_("graph", "Clip id, or final:<compId>"),
            enum_("kind", "Node kind", &kinds),
            num_opt("x", "Editor x", NO, NO),
            num_opt("y", "Editor y", NO, NO),
            json_opt("set", "Initial settings", SET),
        ],
        |p, a| {
            let gptr = graph_of(p, s(a, "graph"))?;
            let kind = s(a, "kind");
            let mut n = json!({ "id": uid("node"), "kind": kind, "x": given(a, "x").cloned().unwrap_or(json!(0)), "y": given(a, "y").cloned().unwrap_or(json!(0)) });
            match kind {
                "mix" => set(&mut n, "base", base_default()),
                "stack" => set(&mut n, "chain", json!([])),
                "blend" => {
                    set(&mut n, "blend", json!("normal"));
                    set(&mut n, "opacity", json!(1));
                }
                "key" => set(&mut n, "key", json!("alpha")),
                "delay" => set(&mut n, "frames", json!(4)),
                _ => {}
            }
            if tru(a, "set") {
                apply_set(p, &mut n, &a["set"])?;
            }
            if kind == "source" && !tru(&n, "source") {
                return fail("A source node needs set.source ({media}, {comp}, {below} or {composite}).");
            }
            let nid = n["id"].clone();
            arr_mut(at_mut(p, &gptr), "nodes").push(n);
            Ok(Some(nid))
        },
    );
    r.def("node.remove", "Remove a node and its wires (not the output).", vec![str_("node", "Node id")], |p, a| {
        let (g, i) = locate_node(p, s(a, "node"))?;
        let graph = at_mut(p, &g.ptr());
        let node = graph["nodes"][i].clone();
        if is(&node, "kind", "output") {
            return fail("The output node stays.");
        }
        if tru(&node, "linked") {
            return fail("This node is the clip itself (its sources, base mix or chain): it stays. Edit it in the rack.");
        }
        arr_mut(graph, "nodes").remove(i);
        arr_mut(graph, "edges").retain(|e| e["from"] != node["id"] && e["to"] != node["id"]);
        Ok(None)
    });
    r.def(
        "node.connect",
        "Wire a node's output into another node's input port (replacing what was on that port).",
        vec![str_("from", "Node id"), str_("to", "Node id"), int_("port", "Input port", 0.0)],
        |p, a| {
            let (sg, si) = locate_node(p, s(a, "from"))?;
            let (dg, di) = locate_node(p, s(a, "to"))?;
            if sg != dg {
                return fail("Those nodes are in different graphs.");
            }
            let graph = at_mut(p, &dg.ptr());
            let (src, dst) = (graph["nodes"][si].clone(), graph["nodes"][di].clone());
            let port = f(a, "port");
            if is(&src, "kind", "output") {
                return fail("The output node has no output.");
            }
            if let Some(max) = fixed_ports(s(&dst, "kind")) {
                if port >= max as f64 {
                    return fail(format!("{} nodes have {max} input{}.", s(&dst, "kind"), if max == 1 { "" } else { "s" }));
                }
            }
            if would_loop(graph, id(&src), id(&dst)) {
                return fail("That wire would make a loop (use a Delay node for feedback-style effects).");
            }
            arr_mut(graph, "edges").retain(|e| !(e["to"] == dst["id"] && f(e, "port") == port));
            arr_mut(graph, "edges").push(json!({ "from": src["id"], "to": dst["id"], "port": a["port"] }));
            Ok(None)
        },
    );
    r.def("node.disconnect", "Remove the wire into a node's input port.", vec![str_("to", "Node id"), int_("port", "Input port", 0.0)], |p, a| {
        let (g, i) = locate_node(p, s(a, "to"))?;
        let graph = at_mut(p, &g.ptr());
        let nid = graph["nodes"][i]["id"].clone();
        let port = f(a, "port");
        arr_mut(graph, "edges").retain(|e| !(e["to"] == nid && f(e, "port") == port));
        Ok(None)
    });
    r.def("node.move", "Move a node in the editor.", vec![str_("node", "Node id"), num_("x", "x", NO, NO), num_("y", "y", NO, NO)], |p, a| {
        let (g, i) = locate_node(p, s(a, "node"))?;
        let n = &mut at_mut(p, &g.ptr())["nodes"][i];
        set(n, "x", num(round(f(a, "x"))));
        set(n, "y", num(round(f(a, "y"))));
        Ok(None)
    });
    r.def(
        "node.set",
        "Change a node's settings: a source's source, a blend's mode and opacity, a key's mode, a delay's frames.",
        vec![str_("node", "Node id"), json_("set", "Settings", SET)],
        |p, a| {
            let (g, i) = locate_node(p, s(a, "node"))?;
            let ptr = format!("{}/nodes/{i}", g.ptr());
            let mut n = at(p, &ptr).clone();
            apply_set(p, &mut n, &a["set"])?;
            *at_mut(p, &ptr) = n;
            Ok(None)
        },
    );
    r.def(
        "node.split",
        "Split a Stack in two at an effect: effects before `at` stay (in the clip's own chain, for the linked stack); the rest go to a new Stack wired after it, with the same source ports. Returns the new node id.",
        vec![str_("node", "Stack node id"), int_("at", "Index of the first effect of the second stack", 1.0)],
        |p, a| {
            let (g, i) = locate_node(p, s(a, "node"))?;
            let node = at(p, &g.ptr())["nodes"][i].clone();
            if !is(&node, "kind", "stack") {
                return fail("Only Stack nodes split.");
            }
            let cptr = chain_of_node(p, &g, i);
            let chain = arr_at(p, &cptr).clone();
            let at_ = f(a, "at");
            if at_ < 1.0 || at_ >= chain.len() as f64 {
                return fail("Split between two effects.");
            }
            let cut = at_ as usize;
            let next = json!({ "id": uid("node"), "kind": "stack", "x": num(f(&node, "x") + 200.0), "y": node["y"], "chain": chain[cut..].to_vec() });
            set_chain_of(p, &g, i, chain[..cut].to_vec());
            // What the stack fed now comes from the second half; the halves are wired in series and share the sources.
            let graph = at_mut(p, &g.ptr());
            let nid = next["id"].clone();
            for e in arr_mut(graph, "edges") {
                if e["from"] == node["id"] {
                    set(e, "from", nid.clone());
                }
            }
            let sources: Vec<Value> = arr(graph, "edges")
                .iter()
                .filter(|e| e["to"] == node["id"] && f(e, "port") > 0.0)
                .map(|e| {
                    let mut x = e.clone();
                    set(&mut x, "to", nid.clone());
                    x
                })
                .collect();
            let edges = arr_mut(graph, "edges");
            edges.push(json!({ "from": node["id"], "to": nid, "port": 0 }));
            edges.extend(sources);
            arr_mut(graph, "nodes").push(next);
            Ok(Some(nid))
        },
    );
    r.def(
        "node.join",
        "Join a Stack with the Stack it feeds (only that one, on its image port) into one. The linked (clip) stack keeps the joined chain.",
        vec![str_("node", "Stack node id (the first of the two)")],
        |p, a| {
            let (g, i) = locate_node(p, s(a, "node"))?;
            let graph = at(p, &g.ptr()).clone();
            let node = graph["nodes"][i].clone();
            let out: Vec<&Value> = arr(&graph, "edges").iter().filter(|e| e["from"] == node["id"]).collect();
            let into = if out.len() == 1 && f(out[0], "port") == 0.0 { arr(&graph, "nodes").iter().position(|n| n["id"] == out[0]["to"]) } else { None };
            let Some(j) = into.filter(|j| is(&node, "kind", "stack") && is(&graph["nodes"][*j], "kind", "stack")) else {
                return fail("Join needs a Stack whose only output goes into another Stack's image input.");
            };
            let into_node = graph["nodes"][j].clone();
            let (c1, c2) = (chain_of_node(p, &g, i), chain_of_node(p, &g, j));
            let mut chain = arr_at(p, &c1).clone();
            chain.extend(arr_at(p, &c2).iter().cloned());
            // Keep whichever is linked to the clip (else the second); the other goes, its wires moving to the keeper.
            let (keep, gone) = if tru(&node, "linked") { (i, j) } else { (j, i) };
            set_chain_of(p, &g, keep, chain);
            let gr = at_mut(p, &g.ptr());
            let (keep_id, gone_id) = (gr["nodes"][keep]["id"].clone(), gr["nodes"][gone]["id"].clone());
            let first_is_gone = gone == i;
            arr_mut(gr, "edges").retain(|e| !(e["from"] == node["id"] && e["to"] == into_node["id"]));
            let edges = arr(gr, "edges").clone();
            let mut moved = vec![];
            for e in &edges {
                if e["from"] == gone_id {
                    let mut x = e.clone();
                    set(&mut x, "from", keep_id.clone());
                    moved.push(x);
                } else if e["to"] == gone_id {
                    // The first stack's image becomes the joined one's; sources fill ports the keeper doesn't use.
                    let port = f(e, "port");
                    if (first_is_gone && port == 0.0) || !edges.iter().any(|x| x["to"] == keep_id && f(x, "port") == port) {
                        let mut x = e.clone();
                        set(&mut x, "to", keep_id.clone());
                        moved.push(x);
                    }
                } else {
                    moved.push(e.clone());
                }
            }
            moved.retain(|e| e["from"] != gone_id && e["to"] != gone_id);
            set(gr, "edges", Value::Array(moved));
            let gone_x = f(&gr["nodes"][gone], "x");
            arr_mut(gr, "nodes").retain(|n| n["id"] != gone_id);
            let k = arr(gr, "nodes").iter().position(|n| n["id"] == keep_id).unwrap();
            let kx = jmin(f(&gr["nodes"][k], "x"), gone_x);
            set(&mut gr["nodes"][k], "x", num(kx));
            Ok(Some(keep_id))
        },
    );
}
