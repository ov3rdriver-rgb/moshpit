//! The JPEG codec against Chrome's (tests/oracle/jpeg-q45.jpg: the fitted first source encoded by
//! OffscreenCanvas.convertToBlob at quality 0.45, and jpeg-q45-decoded.png: that file decoded by Chrome).

use engine::io::load_png;
use engine::jpeg::{decode, encode};
use engine::params::{Params, defaults};
use engine::pipeline::{fit_sources, frame_size};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The entropy-coded data: after the SOS header, before EOI.
fn scan(j: &[u8]) -> &[u8] {
    let i = (0..j.len() - 1).find(|&i| j[i] == 0xff && j[i + 1] == 0xda).unwrap();
    let len = ((j[i + 2] as usize) << 8) | j[i + 3] as usize;
    &j[i + 2 + len..j.len() - 2]
}

fn fitted() -> engine::Frame {
    let src = load_png(root().join("../../../packages/engine/test/goldens/sources/src0.png")).unwrap();
    let (w, h) = frame_size(384.0, "first image", Some((src.width, src.height)));
    fit_sources(&[src], w, h, &Params(defaults(engine::basemix::base_params())))[0].frame.clone()
}

#[test]
fn encodes_the_scan_chrome_writes() {
    let chrome = std::fs::read(root().join("tests/oracle/jpeg-q45.jpg")).unwrap();
    let f = fitted();
    let ours = encode(&f.data, f.width, f.height, 45);
    let (a, b) = (scan(&ours), scan(&chrome));
    let first = a.iter().zip(b).position(|(x, y)| x != y);
    assert!(a == b, "scan differs: {} vs {} bytes, first difference at {first:?}", a.len(), b.len());
}

#[test]
fn decodes_as_chrome_does() {
    let chrome = std::fs::read(root().join("tests/oracle/jpeg-q45.jpg")).unwrap();
    let want = load_png(root().join("tests/oracle/jpeg-q45-decoded.png")).unwrap();
    let got = decode(&chrome).unwrap();
    assert_eq!((got.width, got.height), (want.width, want.height));
    let mut hist = [0usize; 4];
    for i in 0..got.width * got.height {
        let d = (0..3).map(|c| (got.rgba[i * 4 + c] as i32 - want.data[i * 4 + c] as i32).abs()).max().unwrap();
        hist[(d as usize).min(3)] += 1;
    }
    assert_eq!(hist[0], got.width * got.height, "pixels off by 0 / 1 / 2 / more: {hist:?}");
    assert_eq!(got.warnings, 0);
}
