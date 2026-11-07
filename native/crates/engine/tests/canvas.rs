//! Canvas emulation checks against Chrome's rules.

use engine::canvas::Canvas;
use engine::frame::Frame;

fn solid(w: usize, h: usize, c: [u8; 4]) -> Canvas {
    let mut f = Frame::new(w, h);
    for p in f.data.chunks_exact_mut(4) {
        p.copy_from_slice(&c);
    }
    Canvas::from_frame(&f)
}

/// drawImage with a fractional, unturned destination: no antialiasing, a pixel is covered when its centre is.
#[test]
fn unturned_image_edges_round_to_pixel_centres() {
    let red = solid(300, 4, [255, 0, 0, 255]);
    let mut c = Canvas::new(300, 4);
    c.ctx().draw_image_sub(&red.pix, 109.64, 0.0, 22.93, 4.0, 109.64, 0.0, 22.93, 4.0);
    let f = c.to_frame();
    let covered: Vec<usize> = (0..300).filter(|x| f.data[x * 4 + 3] == 255).collect();
    assert_eq!((covered[0], *covered.last().unwrap(), covered.len()), (110, 132, 23), "{covered:?}");
    assert!((0..300).all(|x| f.data[x * 4 + 3] == 0 || f.data[x * 4 + 3] == 255), "no partial coverage");
}
