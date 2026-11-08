//! link.ts: a video's picture and its sound share a `link` id, so moving, trimming, splitting and deleting one does
//! the same to the other. Every command runs through sync_links afterwards.

use crate::doc::*;
use crate::js::*;
use crate::*;
use model::ids::uid;
use serde_json::{Value, json};

#[derive(Clone)]
struct Member {
    id: String,
    audio: bool,
    start: f64,
    end: f64,
}

/// Every linked clip in the project (picture and sound), by link id, in first-seen order.
fn linked(p: &Value) -> Vec<(String, Vec<Member>)> {
    let mut out: Vec<(String, Vec<Member>)> = vec![];
    for c in comps(p) {
        let mut add = |k: &Value, audio: bool| {
            let Some(l) = so(k, "link").filter(|l| !l.is_empty()) else { return };
            let m = Member { id: id(k).to_string(), audio, start: f(k, "start"), end: end(k) };
            match out.iter_mut().find(|(x, _)| x == l) {
                Some((_, g)) => g.push(m),
                None => out.push((l.to_string(), vec![m])),
            }
        };
        for t in arr(c, "tracks") {
            for k in arr(t, "clips") {
                add(k, false);
            }
        }
        for t in arr(c, "audio") {
            for k in arr(t, "clips") {
                add(k, true);
            }
        }
    }
    out
}

fn set_link(p: &mut Value, kid: &str, link: Option<&str>) {
    for c in comps_mut(p) {
        for key in ["tracks", "audio"] {
            for t in arr_mut(c, key) {
                for k in arr_mut(t, "clips") {
                    if !is(k, "id", kid) {
                        continue;
                    }
                    match link {
                        Some(l) => set(k, "link", json!(l)),
                        None => del(k, "link"),
                    }
                }
            }
        }
    }
}

const REMOVES: [&str; 3] = ["clip.remove", "audio.removeClip", "clip.rippleDelete"];
const SPLITS: [&str; 2] = ["clip.split", "audio.splitClip"];

/// After a command: make each link group's untouched members follow the member it changed.
pub fn sync_links(before: &Value, after: &mut Value, name: &str) -> R<()> {
    let was = linked(before);
    if was.is_empty() {
        return Ok(());
    }
    let now = linked(after);
    for (link, members) in was {
        let cur: Vec<Member> = now.iter().find(|(l, _)| *l == link).map(|(_, g)| g.clone()).unwrap_or_default();
        let get = |kid: &str| cur.iter().find(|m| m.id == kid);
        let kept: Vec<&Member> = members.iter().filter(|m| get(&m.id).is_some()).collect();
        if kept.len() < members.len() {
            // A deliberate delete takes the partners with it; anything else (an overwrite) just leaves them.
            if REMOVES.contains(&name) {
                for m in &kept {
                    apply(after, if m.audio { "audio.removeClip" } else { "clip.remove" }, json!({ "clip": m.id }))?;
                }
            }
            continue;
        }
        let added: Vec<&Member> = cur.iter().filter(|m| !members.iter().any(|x| x.id == m.id)).collect();
        if !added.is_empty() {
            if SPLITS.contains(&name) {
                // Split the partners at the same frame; the second halves get a link of their own.
                let fr = added[0].start;
                let second = uid("link");
                for m in &added {
                    set_link(after, &m.id, Some(&second));
                }
                for m in &kept {
                    let c = get(&m.id).unwrap();
                    if fr > c.start && fr < c.end {
                        let r = apply(after, if m.audio { "audio.splitClip" } else { "clip.split" }, json!({ "clip": m.id, "frame": num(fr) }))?;
                        set_link(after, &tpl(r.as_ref()), Some(&second));
                    }
                }
            } else {
                // A copy is a clip of its own.
                for m in &added {
                    set_link(after, &m.id, None);
                }
            }
            continue;
        }
        let Some(lead) = kept.iter().find(|m| {
            let c = get(&m.id).unwrap();
            c.start != m.start || c.end != m.end
        }) else {
            continue;
        };
        let lc = get(&lead.id).unwrap();
        let (ds, de) = (lc.start - lead.start, lc.end - lead.end);
        for m in &kept {
            let c = get(&m.id).unwrap();
            if m.id == lead.id || c.start != m.start || c.end != m.end {
                continue;
            }
            if ds == de {
                apply(after, if m.audio { "audio.moveClip" } else { "clip.move" }, json!({ "clip": m.id, "start": num(jmax(0.0, m.start + ds)) }))?;
            } else {
                let trim = if m.audio { "audio.trimClip" } else { "clip.trim" };
                if ds != 0.0 {
                    apply(after, trim, json!({ "clip": m.id, "edge": "start", "frame": num(jmax(0.0, m.start + ds)) }))?;
                }
                if de != 0.0 {
                    apply(after, trim, json!({ "clip": m.id, "edge": "end", "frame": num(jmax(m.start + ds + 1.0, m.end + de)) }))?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "clip.link",
        "Link a media clip and an audio clip (a picture and its sound): moving, trimming, splitting or deleting one does the other.",
        vec![str_("clip", "Media clip id"), str_("audio", "Audio clip id")],
        |p, a| {
            let link = uid("link");
            set_link(p, s(a, "clip"), Some(&link));
            set_link(p, s(a, "audio"), Some(&link));
            Ok(None)
        },
    );
    r.def("clip.unlink", "Unlink a clip from its picture or sound, so each edits on its own.", vec![str_("clip", "Media or audio clip id")], |p, a| {
        for (_, members) in linked(p) {
            if members.iter().any(|m| is(a, "clip", &m.id)) {
                for m in members {
                    set_link(p, &m.id, None);
                }
            }
        }
        Ok(None)
    });
}
