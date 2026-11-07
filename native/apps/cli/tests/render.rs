//! `cli render` end to end: a .mosh comp against the TypeScript timeline's render of it, and a prototype preset
//! against its golden.

use engine::compare::compare;
use engine::io::load_png;
use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn out_dir() -> PathBuf {
    let d = root().join("../../target/cli-test");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_cli")).args(args).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn renders_a_project_comp_as_the_typescript_timeline() {
    let out = out_dir().join("comp.png");
    let (ok, log) = run(&["render", root().join("tests/fixtures/comp.mosh").to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(ok, "{log}");
    let r = compare(&load_png(&out).unwrap(), &load_png(root().join("tests/fixtures/comp.expected.png")).unwrap());
    println!("comp: delta {:.3} ssim {:.4}", r.delta, r.ssim);
    assert!(r.delta < 1.5 && r.ssim > 0.97, "delta {} ssim {}", r.delta, r.ssim);
}

#[test]
fn renders_a_prototype_preset_with_a_recipe() {
    let g = root().join("../../../packages/engine/test/goldens");
    let preset = out_dir().join("preset.json");
    std::fs::write(&preset, r#"{ "app": "moshpit", "v": 1, "seed": 4417, "aspect": "first image", "bg": "transparent", "base": { "mode": "strips" }, "stack": [] }"#).unwrap();
    let out = out_dir().join("classic.png");
    let srcs: Vec<String> = (0..3).map(|i| g.join(format!("sources/src{i}.png")).to_string_lossy().into_owned()).collect();
    let mut args = vec!["render", preset.to_str().unwrap(), "-o", out.to_str().unwrap(), "--recipe", "Classic mosh", "--size", "512"];
    for s in &srcs {
        args.push("--source");
        args.push(s);
    }
    let (ok, log) = run(&args);
    assert!(ok, "{log}");
    let r = compare(&load_png(&out).unwrap(), &load_png(g.join("recipe-classic-mosh.png")).unwrap());
    assert!(r.delta < 0.01 && r.ssim > 0.999, "delta {} ssim {}", r.delta, r.ssim);
}

#[test]
fn refuses_what_it_cannot_do_yet() {
    let (ok, log) = run(&["render", root().join("tests/fixtures/comp.mosh").to_str().unwrap(), "-o", "x.mp4"]);
    assert!(!ok && log.contains("PNG only"), "{log}");
    let (ok, log) = run(&["render", root().join("tests/fixtures/comp.mosh").to_str().unwrap(), "-o", "x.png", "--frame", "5"]);
    assert!(!ok && log.contains("outside"), "{log}");
    let (ok, _) = run(&["nope"]);
    assert!(!ok);
}
