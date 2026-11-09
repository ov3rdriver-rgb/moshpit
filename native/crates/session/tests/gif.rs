//! A GIF imports as a video (as the Electron app plays GIFs): FilmCraft decodes it; its first frame is the still a
//! file that won't open falls back to.

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};

#[test]
fn gifs_play_or_hold() {
    let dir = std::env::temp_dir().join(format!("moshpit-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("three.gif");
    {
        let mut enc = GifEncoder::new(std::fs::File::create(&path).unwrap());
        enc.set_repeat(Repeat::Infinite).unwrap();
        for c in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
            let img = RgbaImage::from_pixel(32, 24, image::Rgba(c));
            enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
    }
    let lib = media::Library::new();
    let item = session::files::probe(&lib, path.to_str().unwrap()).unwrap();
    assert_eq!((item["width"].as_u64(), item["height"].as_u64()), (Some(32), Some(24)));
    // FilmCraft decodes GIFs (and the ffmpeg proxy would otherwise): it plays as a three-frame video.
    let v = &item["video"];
    assert!(v.is_object(), "a GIF is a video: {item}");
    assert_eq!(v["frames"].as_i64(), Some(3), "{item}");
    assert!((v["duration"].as_f64().unwrap() - 0.3).abs() < 0.01, "{item}");
    let _ = std::fs::remove_dir_all(&dir);
}
