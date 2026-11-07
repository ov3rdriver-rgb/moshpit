//! The format tests from packages/project/test (file format), on fixtures written by the TypeScript project
//! package (packages/engine/oracle/project.oracle.ts): every version opens, and v6 files round-trip.

use model::{KeepAll, Obj, PROJECT_VERSION, Resolver, from_file, migrate, to_file};
use serde_json::{Value, json};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn keep(s: &str) -> String {
    s.to_string()
}

/// Knows one effect (rgb) with its defaults, and fills the base mode, like the engine's resolver would.
struct RgbOnly;
impl Resolver for RgbOnly {
    fn knows(&self, t: &str) -> bool {
        t == "rgb"
    }
    fn effect_params(&self, _: &str, v: &Obj) -> Obj {
        let mut o: Obj = serde_json::from_value(json!({ "rx": 14, "ry": 0, "bx": -10, "by": 4 })).unwrap();
        for (k, x) in v {
            if o.contains_key(k) {
                o.insert(k.clone(), x.clone());
            }
        }
        o
    }
    fn base_params(&self, v: &Obj) -> Obj {
        let mut o = v.clone();
        o.entry("mode").or_insert(json!("strips"));
        o
    }
}

#[test]
fn opens_a_v1_project() {
    let p = from_file(&fixture("v1.mosh"), &|r| format!("/p/{r}"), &RgbOnly).unwrap();
    assert_eq!(p.main_comp, "main");
    let c = p.main();
    assert_eq!((c.fps, c.frames, c.seed, c.long_side), (30.0, 1.0, 5.0, 768.0));
    assert!(c.final_chain.is_empty());
    let t = &c.tracks[0];
    assert_eq!((t.name.as_str(), t.blend.as_str(), t.opacity, t.mute, t.solo), ("Track 1", "normal", 1.0, false, false));
    let k = &t.clips[0];
    assert_eq!((k.start, k.length, k.kind.as_str()), (0.0, 1.0, "mosh"));
    assert_eq!(k.sources[0].media.as_deref(), Some("img"));
    assert!(k.chain[0].params.contains_key("rx"));
    assert_eq!(k.chain[0].seed_mode.kind, "fixed");
    assert_eq!(p.media[0].path.as_deref(), Some("/p/a.png"));
    assert_eq!((p.tempo.bpm, p.tempo.offset, p.tempo.beats_per_bar), (120.0, 0.0, 4.0));
    assert!(c.audio.is_empty() && c.automation.is_empty() && p.patterns.is_empty() && p.markers.is_empty());
}

#[test]
fn opens_a_v2_project_with_a_video_and_in_point() {
    let p = from_file(&fixture("v2.mosh"), &|r| format!("/p/{r}"), &KeepAll).unwrap();
    let k = &p.main().tracks[0].clips[0];
    assert_eq!((k.start, k.length), (0.0, 100.0));
    assert_eq!((k.sources[0].media.as_deref(), k.sources[0].in_), (Some("vid"), Some(1.5)));
    assert_eq!(Value::Object(p.media[0].video.clone().unwrap()), json!({ "fps": 25, "duration": 4, "frames": 100, "hasAudio": true }));
}

#[test]
fn v3_clips_open_as_mosh_clips() {
    let p = from_file(&fixture("v3.mosh"), &keep, &KeepAll).unwrap();
    assert_eq!(p.main().tracks[0].clips[0].kind, "mosh");
}

#[test]
fn v4_projects_open_with_no_audio_tracks() {
    let raw: Value = serde_json::from_str(&fixture("v4.mosh")).unwrap();
    assert!(raw["comps"][0].get("audio").is_none());
    assert!(from_file(&fixture("v4.mosh"), &keep, &KeepAll).unwrap().main().audio.is_empty());
}

#[test]
fn v5_projects_open_with_no_automation() {
    let p = from_file(&fixture("v5.mosh"), &keep, &KeepAll).unwrap();
    assert!(p.main().automation.is_empty() && p.patterns.is_empty());
}

#[test]
fn every_version_migrates_to_current() {
    for f in ["v1.mosh", "v2.mosh", "v3.mosh", "v4.mosh", "v5.mosh", "v6-new.mosh", "v6-busy.mosh"] {
        let v = migrate(&serde_json::from_str(&fixture(f)).unwrap()).unwrap();
        assert_eq!(v["version"], json!(PROJECT_VERSION), "{f}");
    }
}

/// v6-busy has a node graph, whose mix and stack nodes need the engine's schemas: the engine tests load it.
#[test]
fn loads_v6_exactly_as_the_typescript_loader() {
    for name in ["v6-new"] {
        let p = from_file(&fixture(&format!("{name}.mosh")), &|r| r.replace("../art/", "/art/"), &KeepAll).unwrap();
        let expected: Value = serde_json::from_str(&fixture(&format!("{name}.expected.json"))).unwrap();
        assert_eq!(serde_json::to_value(&p).unwrap(), expected, "{name}");
    }
}

#[test]
fn round_trips_v6_with_relative_paths() {
    for name in ["v6-new.mosh", "v6-busy.mosh"] {
        let text = fixture(name);
        let p = from_file(&text, &|r| r.replace("../art/", "/art/"), &KeepAll).unwrap();
        let back = to_file(&p, &|a| a.replace("/art/", "../art/"));
        // Loading fills graph nodes (a mix's base, a stack's chain), as the TypeScript loader does; after that
        // a file saves back exactly as it loaded.
        if name == "v6-new.mosh" {
            assert_eq!(back, serde_json::from_str::<Value>(&text).unwrap(), "{name}");
        }
        let again = to_file(&from_file(&back.to_string(), &|r| r.replace("../art/", "/art/"), &KeepAll).unwrap(), &|a| a.replace("/art/", "../art/"));
        assert_eq!(again, back, "{name}");
        // Integers stay integers in the text.
        assert!(!serde_json::to_string(&back).unwrap().contains("4417.0"));
    }
}

#[test]
fn refuses_newer_files_and_non_projects() {
    let e = migrate(&json!({ "app": "moshpit", "version": PROJECT_VERSION + 1 })).unwrap_err();
    assert!(e.0.contains("newer"), "{e}");
    assert!(migrate(&json!({ "app": "other", "version": 1 })).is_err());
    assert!(migrate(&json!({ "app": "moshpit", "version": 1.5 })).is_err());
    assert!(migrate(&json!({ "app": "moshpit", "version": 0 })).unwrap_err().0.contains("No migration"));
}

#[test]
fn drops_unknown_effects_and_fills_seed_modes() {
    let mut raw: Value = serde_json::from_str(&fixture("v1.mosh")).unwrap();
    let chain = raw["comps"][0]["tracks"][0]["clips"][0]["chain"].as_array_mut().unwrap();
    chain.push(json!({ "id": "fx_2", "type": "nope", "on": true, "params": {} }));
    chain.push(json!({ "id": "fx_3", "type": "rgb", "on": false, "params": { "rx": 3 } }));
    let p = model::from_value(&raw, &keep, &RgbOnly).unwrap();
    let ch = &p.main().tracks[0].clips[0].chain;
    assert_eq!(ch.len(), 2);
    assert_eq!(ch[1].seed_mode.kind, "fixed");
    assert_eq!(ch[1].params["rx"], json!(3));
    assert_eq!(ch[1].params["bx"], json!(-10));
}
