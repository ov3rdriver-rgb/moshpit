//! autoselect.ts: a ripple edit made on one track also acts on every other auto-selected track of the comp,
//! picture and sound alike. Opening a range pushes their later clips right; closing one removes those frames.
//! Locked, frozen and return tracks never follow.

use crate::core::{clone_clip, shift_ins};
use crate::js::*;
use model::ids::uid;
use serde_json::{Value, json};

/// How clips of a kind move their in-points and copy themselves.
pub enum Ops<'a> {
    /// Picture clips: in-points on the sources (seconds for videos, frames for comps).
    Picture { media: &'a Value, fps: f64 },
    /// Sound clips: the in-point is seconds into the audio; a cut-off tail starts without the fade-in.
    Sound { fps: f64 },
}

impl Ops<'_> {
    fn ins(&self, c: &mut Value, frames: f64) {
        match self {
            Ops::Picture { media, fps } => shift_ins(media, arr_mut(c, "sources"), frames, *fps),
            Ops::Sound { fps } => {
                let v = jmax(0.0, f(c, "in") + frames / fps);
                set(c, "in", num(v));
            }
        }
    }
    fn copy(&self, c: &Value) -> R<Value> {
        match self {
            Ops::Picture { .. } => clone_clip(c),
            Ops::Sound { .. } => {
                let mut k = c.clone();
                set(&mut k, "id", json!(uid("aclip")));
                del(&mut k, "fadeIn");
                Ok(k)
            }
        }
    }
}

/// Open a gap of `len` frames at `at`: clips at or after it move right, one spanning it is split around it.
pub fn open_range(clips: &mut Vec<Value>, at: f64, len: f64, ops: &Ops) -> R<()> {
    if !(len > 0.0) {
        return Ok(());
    }
    let mut tails = vec![];
    for k in clips.iter_mut() {
        let (ks, ke) = (f(k, "start"), end(k));
        if ks >= at {
            set(k, "start", num(ks + len));
        } else if ke > at {
            let mut tail = ops.copy(k)?;
            ops.ins(&mut tail, at - ks);
            set(&mut tail, "start", num(at + len));
            set(&mut tail, "length", num(ke - at));
            set(k, "length", num(at - ks));
            tails.push(tail);
        }
    }
    clips.extend(tails);
    sort_by_num(clips, "start");
    Ok(())
}

/// Remove the frames [a, b) from a track: clips inside go, clips over an edge are trimmed to it, a clip spanning
/// the range is cut around it, and everything after moves left.
pub fn close_range(clips: &mut Vec<Value>, a: f64, b: f64, ops: &Ops) -> R<()> {
    let d = b - a;
    if !(d > 0.0) {
        return Ok(());
    }
    let mut tails = vec![];
    let mut i = clips.len();
    while i > 0 {
        i -= 1;
        let (ks, e) = (f(&clips[i], "start"), end(&clips[i]));
        if e <= a {
            continue;
        }
        if ks >= b {
            set(&mut clips[i], "start", num(ks - d));
        } else if ks >= a && e <= b {
            clips.remove(i);
        } else if ks < a && e > b {
            let mut tail = ops.copy(&clips[i])?;
            ops.ins(&mut tail, b - ks);
            set(&mut tail, "start", num(a));
            set(&mut tail, "length", num(e - b));
            set(&mut clips[i], "length", num(a - ks));
            tails.push(tail);
        } else if ks < a {
            set(&mut clips[i], "length", num(a - ks));
        } else {
            ops.ins(&mut clips[i], b - ks);
            set(&mut clips[i], "length", num(e - b));
            set(&mut clips[i], "start", num(a));
        }
    }
    clips.extend(tails);
    sort_by_num(clips, "start");
    Ok(())
}

/// Ripple the other auto-selected tracks of comp `c` as the edited track (`except`) just rippled: `delta` > 0
/// opens that many frames at `from`, `delta` < 0 closes [from + delta, from).
pub fn ripple_others(p: &mut Value, c: usize, except: &str, from: f64, delta: f64) -> R<()> {
    if delta == 0.0 || delta.is_nan() {
        return Ok(());
    }
    let media = p["media"].clone();
    let comp = &mut p["comps"][c];
    let fps = f(comp, "fps");
    let (pic, snd) = (Ops::Picture { media: &media, fps }, Ops::Sound { fps });
    for t in arr_mut(comp, "tracks") {
        if is(t, "id", except) || !tru(t, "autoSelect") || tru(t, "locked") || tru(t, "frozen") || tru(t, "return") {
            continue;
        }
        let clips = arr_mut(t, "clips");
        if delta > 0.0 { open_range(clips, from, delta, &pic)? } else { close_range(clips, from + delta, from, &pic)? }
    }
    for t in arr_mut(comp, "audio") {
        if is(t, "id", except) || !tru(t, "autoSelect") {
            continue;
        }
        let clips = arr_mut(t, "clips");
        if delta > 0.0 { open_range(clips, from, delta, &snd)? } else { close_range(clips, from + delta, from, &snd)? }
    }
    Ok(())
}
