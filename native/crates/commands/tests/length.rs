//! A comp's length leaves its clips alone (DECISIONS.md, 2026-12-02): typing a length applied each digit on its
//! way (2, 24, 240, 2400), and each shorter length cut or deleted clips for good.

use serde_json::{Value, json};

fn clips(p: &Value) -> Vec<(f64, f64)> {
    p["comps"][0]["tracks"][0]["clips"].as_array().unwrap().iter().map(|k| (k["start"].as_f64().unwrap(), k["length"].as_f64().unwrap())).collect()
}

#[test]
fn a_length_change_keeps_every_clip() {
    let mut p = commands::new_project(vec![]);
    let comp = p["comps"][0]["id"].clone();
    p["comps"][0]["frames"] = json!(300);
    let clip = |id: &str, start: f64, length: f64| json!({ "id": id, "kind": "mosh", "start": start, "length": length, "sources": [], "chain": [] });
    p["comps"][0]["tracks"][0]["clips"] = json!([clip("a", 0.0, 100.0), clip("b", 100.0, 100.0), clip("c", 200.0, 100.0)]);
    let before = clips(&p);
    let mut q = p.clone();
    for frames in [2, 24, 240, 2400] {
        q = commands::run_command(&q, "comp.set", &json!({ "comp": comp, "frames": frames })).unwrap().0;
    }
    assert_eq!(q["comps"][0]["frames"], json!(2400));
    assert_eq!(clips(&q), before, "the clips are as they were");
}

#[test]
fn a_still_comp_taking_a_length_stretches_its_stills() {
    let mut p = commands::new_project(vec![]);
    let comp = p["comps"][0]["id"].clone();
    p["comps"][0]["frames"] = json!(1);
    p["comps"][0]["tracks"][0]["clips"] = json!([{ "id": "a", "kind": "mosh", "start": 0, "length": 1, "sources": [], "chain": [] }]);
    let q = commands::run_command(&p, "comp.set", &json!({ "comp": comp, "frames": 120 })).unwrap().0;
    assert_eq!(clips(&q), vec![(0.0, 120.0)]);
}
