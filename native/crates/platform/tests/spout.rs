//! A sender seen as a Spout receiver sees it: listed, its texture opened by handle on another device, the pixels
//! the same; a second sender with the same name gets `_2`; dropping takes the name out of the list.
#![cfg(windows)]

use platform::spout::{Sender, active, receive, senders};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn wait_frames(s: &Sender, n: u64) {
    let t = Instant::now();
    while s.stats().frames.load(Ordering::Relaxed) < n {
        assert!(t.elapsed() < Duration::from_secs(10), "no frame sent: {}", s.stats().error.lock().unwrap());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn picture(w: usize, h: usize, k: u8) -> Vec<u8> {
    let mut v = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, k, if x < w / 2 { 255 } else { 128 }]);
        }
    }
    v
}

#[test]
fn a_receiver_gets_the_picture() {
    let name = format!("platform-test-{}", std::process::id());
    let s = Sender::start(&name).unwrap();
    assert_eq!(s.name(), name);
    assert!(senders().contains(&name), "{:?}", senders());
    assert_eq!(active().as_deref(), Some(name.as_str()));

    let a = picture(64, 48, 10);
    s.send(64, 48, a.clone());
    wait_frames(&s, 1);
    let (w, h, got) = receive(&name).unwrap();
    assert_eq!((w, h), (64, 48));
    assert!(got == a, "the received picture differs");

    // A new size makes a new texture; receivers follow the handle.
    std::thread::sleep(Duration::from_millis(20));
    let b = picture(33, 17, 200);
    s.send(33, 17, b.clone());
    wait_frames(&s, 2);
    let (w, h, got) = receive(&name).unwrap();
    assert_eq!((w, h), (33, 17));
    assert!(got == b);

    let twin = Sender::start(&name).unwrap();
    assert_eq!(twin.name(), format!("{name}_2"));
    drop(twin);
    drop(s);
    let left = senders();
    assert!(!left.contains(&name) && !left.contains(&format!("{name}_2")), "{left:?}");
    assert_ne!(active().as_deref(), Some(name.as_str()));
}
