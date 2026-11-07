//! The ffmpeg fallback: a video FilmCraft can't decode (MPEG-4 Part 2, as archive footage often is) opens
//! through a ProRes/DNxHD proxy. Skipped without an ffmpeg that can write both the test file and a proxy
//! (MOSHPIT_FFMPEG or the PATH).

use std::process::Command;

#[test]
fn undecodable_video_opens_through_a_proxy() {
    let Some((ff, _)) = media::proxy::ffmpeg() else {
        println!("no capable ffmpeg: skipped");
        return;
    };
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/proxy-test");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join(format!("mp4v-{}.mp4", std::process::id()));
    let ok = Command::new(&ff)
        .args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=2", "-c:v", "mpeg4"])
        .arg(&src)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        println!("{ff} can't write MPEG-4 Part 2: skipped");
        return;
    }
    let lib = media::Library::new();
    let path = src.to_str().unwrap();
    let f = lib.video_frame(path, 1.0, 160, 120).expect("opens through a proxy");
    let lit = f.data.chunks_exact(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 60).count();
    assert!(lit > f.data.len() / 8, "the proxy's frame should show the test pattern");
    let _ = std::fs::remove_file(&src);
    let stem = src.file_stem().unwrap().to_string_lossy().into_owned();
    for e in std::fs::read_dir(media::proxy::dir()).unwrap().flatten() {
        if e.file_name().to_string_lossy().starts_with(&format!("{stem}-")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
