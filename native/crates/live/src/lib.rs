//! Live control (live.ts): MIDI from every input port (midir; ports plugged in later are picked up) and OSC on UDP
//! (rosc; port 9000 or MOSHPIT_OSC_PORT) arrive as [`Event`]s. [`Live::handle`] runs one on a document: MIDI/OSC
//! learn, the project's mappings (a burst of knob moves is one undo step), and the comp's live triggers ('midi
//! note' and 'osc'); [`Live::tick`] closes gates and settles knob turns.

use commands::doc::comp_effects;
use control::Doc;
use engine::params::Kind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One incoming control message: a CC (value 0–1), a note (on/off, velocity 0–1) or an OSC message.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Cc { channel: u8, number: u8, value: f64 },
    Note { channel: u8, number: u8, on: bool, value: f64 },
    Osc { address: String, args: Vec<Value> },
    /// An onset on the live audio input (fires 'onset' triggers on the live track).
    LiveOnset,
    /// The tempo of incoming MIDI clock (24 ticks a beat), when it changes.
    Tempo { bpm: f64 },
    /// MIDI start, continue or stop.
    Transport(Transport),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transport {
    Start,
    Continue,
    Stop,
}

/// MIDI clock in: the tempo from the time between ticks (24 a beat), averaged over the last two beats and rounded
/// to a tenth of a BPM. A gap of over half a second starts the count again.
#[derive(Default)]
pub struct ClockIn {
    ticks: std::collections::VecDeque<u64>,
    sent: f64,
    since: u32,
}

impl ClockIn {
    /// A tick at `t` microseconds: the tempo, when it is known and differs from the last one answered (at most
    /// once a beat).
    pub fn tick(&mut self, t: u64) -> Option<f64> {
        if self.ticks.back().is_some_and(|last| t < *last || t - *last > 500_000) {
            self.ticks.clear();
            self.since = 0;
        }
        self.ticks.push_back(t);
        if self.ticks.len() > 49 {
            self.ticks.pop_front();
        }
        self.since += 1;
        if self.ticks.len() < 25 || self.since < 24 {
            return None;
        }
        let span = (self.ticks.back()? - self.ticks.front()?) as f64 / (self.ticks.len() - 1) as f64;
        if span <= 0.0 {
            return None;
        }
        let bpm = ((60_000_000.0 / (span * 24.0)) * 10.0).round() / 10.0;
        self.since = 0;
        if !(20.0..=400.0).contains(&bpm) || (bpm - self.sent).abs() < 0.05 {
            return None;
        }
        self.sent = bpm;
        Some(bpm)
    }

    /// The clock stopped or restarted: forget its ticks (the tempo last answered stays, so the same one isn't sent
    /// again).
    pub fn reset(&mut self) {
        self.ticks.clear();
        self.since = 0;
    }
}

/// A MIDI real-time message as a transport event (start 0xFA, continue 0xFB, stop 0xFC).
pub fn midi_transport(status: u8) -> Option<Transport> {
    match status {
        0xfa => Some(Transport::Start),
        0xfb => Some(Transport::Continue),
        0xfc => Some(Transport::Stop),
        _ => None,
    }
}

impl Event {
    /// The mapping source it matches (`{kind, channel, number}` or `{kind:"osc", address}`), key order as stored.
    pub fn source(&self) -> Value {
        match self {
            Event::Cc { channel, number, .. } => json!({ "kind": "cc", "channel": channel, "number": number }),
            Event::Note { channel, number, .. } => json!({ "kind": "note", "channel": channel, "number": number }),
            Event::Osc { address, .. } => json!({ "kind": "osc", "address": address }),
            Event::LiveOnset => json!({ "kind": "live onset" }),
            Event::Tempo { .. } => json!({ "kind": "clock" }),
            Event::Transport(_) => json!({ "kind": "transport" }),
        }
    }
    /// The 0–1 value it carries: a CC or velocity (0 for note-off), or an OSC message's first number (clamped; 1
    /// without one).
    pub fn value(&self) -> f64 {
        match self {
            Event::Cc { value, .. } => *value,
            Event::Note { on, value, .. } => if *on { *value } else { 0.0 },
            Event::Osc { args, .. } => args.iter().find_map(Value::as_f64).map_or(1.0, |n| n.clamp(0.0, 1.0)),
            Event::LiveOnset | Event::Tempo { .. } | Event::Transport(_) => 1.0,
        }
    }
    /// An event from JSON (the control API's `app.control`, for tests): `{kind:"cc"|"note", channel, number,
    /// value, on?}` or `{kind:"osc", address, args?}`.
    pub fn from_json(v: &Value) -> Result<Event, String> {
        let n = |k: &str| v[k].as_f64().ok_or(format!("A control event needs {k}."));
        match v["kind"].as_str() {
            Some("cc") => Ok(Event::Cc { channel: n("channel")? as u8, number: n("number")? as u8, value: n("value")? }),
            Some("note") => Ok(Event::Note { channel: n("channel")? as u8, number: n("number")? as u8, on: v["on"] != false, value: v["value"].as_f64().unwrap_or(1.0) }),
            Some("live onset") => Ok(Event::LiveOnset),
            Some("clock") => Ok(Event::Tempo { bpm: n("bpm")? }),
            Some("transport") => match v["state"].as_str() {
                Some("start") => Ok(Event::Transport(Transport::Start)),
                Some("continue") => Ok(Event::Transport(Transport::Continue)),
                Some("stop") => Ok(Event::Transport(Transport::Stop)),
                _ => Err("A transport event needs state: start, continue or stop.".into()),
            },
            Some("osc") => Ok(Event::Osc { address: v["address"].as_str().ok_or("An OSC event needs an address.")?.to_string(), args: v["args"].as_array().cloned().unwrap_or_default() }),
            _ => Err("A control event is {kind:\"cc\"|\"note\", channel, number, value} or {kind:\"osc\", address, args}.".into()),
        }
    }
}

/// Parse a raw MIDI message (status byte and data) into an event; anything else is None.
pub fn midi_event(data: &[u8]) -> Option<Event> {
    let (st, d1, d2) = (*data.first()?, *data.get(1).unwrap_or(&0), *data.get(2).unwrap_or(&0));
    let (kind, channel) = (st & 0xf0, (st & 0x0f) + 1);
    match kind {
        0xb0 => Some(Event::Cc { channel, number: d1, value: d2 as f64 / 127.0 }),
        0x90 | 0x80 => Some(Event::Note { channel, number: d1, on: kind == 0x90 && d2 > 0, value: d2 as f64 / 127.0 }),
        _ => None,
    }
}

/// OSC packets as events (bundles flattened).
pub fn osc_events(buf: &[u8]) -> Vec<Event> {
    fn walk(p: rosc::OscPacket, out: &mut Vec<Event>) {
        match p {
            rosc::OscPacket::Message(m) => {
                let args = m
                    .args
                    .into_iter()
                    .filter_map(|a| match a {
                        rosc::OscType::Float(f) => Some(json!(f as f64)),
                        rosc::OscType::Double(f) => Some(json!(f)),
                        rosc::OscType::Int(i) => Some(json!(i)),
                        rosc::OscType::Long(i) => Some(json!(i)),
                        rosc::OscType::Bool(b) => Some(json!(b)),
                        rosc::OscType::String(s) => Some(json!(s)),
                        _ => None,
                    })
                    .collect();
                out.push(Event::Osc { address: m.addr, args });
            }
            rosc::OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| walk(p, out)),
        }
    }
    let mut out = vec![];
    if let Ok((_, p)) = rosc::decoder::decode_udp(buf) {
        walk(p, &mut out);
    }
    out
}

/// The OSC port: MOSHPIT_OSC_PORT, else 9000.
pub fn osc_port() -> u16 {
    std::env::var("MOSHPIT_OSC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(9000)
}

/// The inputs: MIDI ports and the OSC socket, feeding one channel. `wake` runs after each event (repaint the UI).
pub struct Inputs {
    pub rx: Receiver<Event>,
    tx: Sender<Event>,
    status: Arc<Mutex<(usize, String)>>,
}

impl Inputs {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Inputs {
        let (tx, rx) = channel();
        let tx_keep = tx.clone();
        let status = Arc::new(Mutex::new((0, String::new())));
        // OSC: any interface, so a phone or another machine on the network can send.
        let port = osc_port();
        let osc = match std::net::UdpSocket::bind(("0.0.0.0", port)) {
            Ok(sock) => {
                let (tx, wake) = (tx.clone(), wake.clone());
                std::thread::Builder::new()
                    .name("osc".into())
                    .spawn(move || {
                        let mut buf = vec![0u8; 65536];
                        while let Ok(n) = sock.recv(&mut buf) {
                            for e in osc_events(&buf[..n]) {
                                if tx.send(e).is_err() {
                                    return;
                                }
                            }
                            wake();
                        }
                    })
                    .ok();
                format!("OSC on UDP {port}")
            }
            Err(e) => format!("OSC off (UDP {port}: {e})"),
        };
        status.lock().unwrap().1 = osc;
        let st = status.clone();
        std::thread::Builder::new().name("midi".into()).spawn(move || midi_loop(tx, wake, st)).ok();
        Inputs { rx, tx: tx_keep, status }
    }

    /// A sender into the same channel (live audio onsets go this way).
    pub fn sender(&self) -> Sender<Event> {
        self.tx.clone()
    }

    /// "2 MIDI inputs · OSC on UDP 9000".
    pub fn status(&self) -> String {
        let s = self.status.lock().unwrap();
        format!("{} MIDI input{} · {}", s.0, if s.0 == 1 { "" } else { "s" }, s.1)
    }
}

/// Keep a connection to every MIDI input port, looking for new ones every two seconds.
fn midi_loop(tx: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>, status: Arc<Mutex<(usize, String)>>) {
    let mut conns: HashMap<String, midir::MidiInputConnection<()>> = HashMap::new();
    loop {
        if let Ok(probe) = midir::MidiInput::new("moshpit-probe") {
            let names: Vec<(String, midir::MidiInputPort)> = probe.ports().into_iter().filter_map(|p| probe.port_name(&p).ok().map(|n| (n, p))).collect();
            conns.retain(|n, _| names.iter().any(|(m, _)| m == n));
            for (name, port) in names {
                if conns.contains_key(&name) {
                    continue;
                }
                let Ok(input) = midir::MidiInput::new("moshpit") else { continue };
                let (tx, wake) = (tx.clone(), wake.clone());
                let mut input = input;
                // Real-time messages (clock, start, stop) come through too.
                input.ignore(midir::Ignore::SysexAndActiveSense);
                let mut clock = ClockIn::default();
                if let Ok(c) = input.connect(&port, "moshpit-in", move |stamp, data, _| {
                    let e = match data.first() {
                        Some(0xf8) => clock.tick(stamp).map(|bpm| Event::Tempo { bpm }),
                        Some(st) if midi_transport(*st).is_some() => {
                            clock.reset();
                            midi_transport(*st).map(Event::Transport)
                        }
                        _ => midi_event(data),
                    };
                    if let Some(e) = e {
                        let _ = tx.send(e);
                        wake();
                    }
                }, ()) {
                    conns.insert(name, c);
                }
            }
            status.lock().unwrap().0 = conns.len();
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Map 0–1 onto a setting (denormalize): numbers across their range (stepped), choices by index, switches at half.
pub fn denormalize(kind: &Kind, v: f64) -> Option<Value> {
    let u = v.clamp(0.0, 1.0);
    match kind {
        Kind::Number { min, max, step, .. } => {
            let raw = min + u * (max - min);
            Some(engine::params::num_value(((raw / step).round() * step).clamp(*min, *max)))
        }
        Kind::Enum { options, .. } => Some(json!(options[((u * options.len() as f64).floor() as usize).min(options.len().saturating_sub(1))])),
        Kind::Bool { .. } => Some(json!(u >= 0.5)),
        _ => None,
    }
}

/// The command that writes `value` to a target.
fn write(t: &Value, value: Value) -> (&'static str, Value) {
    if t.get("macro").is_some() {
        ("macro.set", json!({ "macro": t["macro"], "value": value }))
    } else if let Some(k) = t["look"].as_str() {
        ("look.set", json!({ "comp": t["comp"], "set": { k: value } }))
    } else if t.get("effect").is_some() {
        ("param.set", json!({ "effect": t["effect"], "key": t["param"], "value": value }))
    } else if t.get("base").is_some() {
        ("base.set", json!({ "clip": t["base"], "key": t["param"], "value": value }))
    } else if t.get("media").is_some() {
        ("media.set", json!({ "media": t["media"], "generator": { "params": { t["param"].as_str().unwrap_or(""): value } } }))
    } else if t["prop"] == "send" {
        ("track.send", json!({ "track": t["track"], "to": t["to"], "level": value }))
    } else {
        ("track.set", json!({ "track": t["track"], "opacity": value }))
    }
}

/// What a message did, for the status line.
#[derive(Debug, Default)]
pub struct Outcome {
    /// "Mapped CC 74 · ch 1 → …" after a learn, or an error.
    pub status: Option<String>,
    /// Triggers fired.
    pub fired: usize,
    /// Markers recorded (Record hits as markers).
    pub marked: usize,
}

/// Live state: what's learning, the last message, hit counts, gates waiting to close, knob turns to settle.
#[derive(Default)]
pub struct Live {
    /// The setting waiting for a knob (MIDI/OSC learn).
    pub learn: Option<Value>,
    /// The last message, e.g. "CC 74 · ch 1".
    pub last: Option<String>,
    hits: HashMap<String, u64>,
    gates: Vec<(Instant, String, String)>,
    moved: Option<Instant>,
    rng: u64,
    /// Record hits as markers: while the comp plays, each live hit (an onset, a note-on, an OSC message) drops a
    /// marker at the playhead, named for it.
    pub record: bool,
}

impl Live {
    fn chance(&mut self) -> f64 {
        // xorshift, seeded from the clock: live hits needn't repeat.
        if self.rng == 0 {
            self.rng = Instant::now().elapsed().as_nanos() as u64 ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Handle one message: learn, mappings, then live triggers.
    pub fn handle(&mut self, d: &mut Doc, e: &Event) -> Outcome {
        let mut out = Outcome::default();
        // MIDI clock and transport are the app's to follow: never learnt, never a hit.
        if matches!(e, Event::Tempo { .. } | Event::Transport(_)) {
            return out;
        }
        let hit = matches!(e, Event::LiveOnset | Event::Note { on: true, .. } | Event::Osc { .. });
        if self.record && hit && d.playing() && self.learn.is_none() {
            let name = if *e == Event::LiveOnset { "onset".to_string() } else { commands::source_label(&e.source()) };
            if d.run("marker.add", &json!({ "frame": d.frame().round(), "name": name })).is_ok() {
                out.marked += 1;
            }
        }
        if *e == Event::LiveOnset {
            let triggers = d.comp()["triggers"].as_array().cloned().unwrap_or_default();
            for tr in triggers.iter().filter(|t| t["source"] == "onset" && t["track"] == "live") {
                if self.fire(d, tr) {
                    out.fired += 1;
                }
            }
            return out;
        }
        let source = e.source();
        let label = commands::source_label(&source);
        self.last = Some(label.clone());
        // Learn: the first CC, note-on or OSC message maps to the setting waiting for it.
        if self.learn.is_some() && !matches!(e, Event::Note { on: false, .. }) {
            let target = self.learn.take().unwrap();
            out.status = Some(match d.run("control.add", &json!({ "source": source, "target": target })) {
                Ok(_) => format!("Mapped {label} to {}.", target_name(d, &target)),
                Err(err) => err,
            });
            return out;
        }
        let same = |a: &Value| serde_json::to_string(a).ok() == serde_json::to_string(&source).ok();
        let maps: Vec<Value> = d.project["controls"].as_array().into_iter().flatten().filter(|m| same(&m["source"])).cloned().collect();
        for m in maps {
            let media = d.project["media"].as_array().cloned().unwrap_or_default();
            let def = d.project["comps"].as_array().into_iter().flatten().find_map(|c| commands::target_def(c, &m["target"], &media));
            let Some(def) = def else { continue };
            let (lo, hi) = (m["min"].as_f64().unwrap_or(0.0), m["max"].as_f64().unwrap_or(1.0));
            let Some(value) = denormalize(&def.kind, lo + (hi - lo) * e.value()) else { continue };
            let (name, args) = write(&m["target"], value);
            if let Err(err) = d.run_merged(name, &args, &format!("ctl:{}", m["id"].as_str().unwrap_or(""))) {
                out.status = Some(format!("{label}: {err}"));
            }
            self.moved = Some(Instant::now());
        }
        // Live triggers: a note-on on the trigger's note and channel (or any), or its OSC address.
        let triggers = d.comp()["triggers"].as_array().cloned().unwrap_or_default();
        for tr in triggers {
            let hit = match (tr["source"].as_str(), e) {
                (Some("midi note"), Event::Note { on: true, number, channel, .. }) => tr["note"].as_u64().is_none_or(|n| n == *number as u64) && tr["channel"].as_u64().is_none_or(|c| c == *channel as u64),
                (Some("osc"), Event::Osc { address, .. }) => tr["address"].as_str() == Some(address.as_str()),
                _ => false,
            };
            if hit && self.fire(d, &tr) {
                out.fired += 1;
            }
        }
        out
    }

    /// Fire a trigger: every Nth hit, at its chance.
    fn fire(&mut self, d: &mut Doc, tr: &Value) -> bool {
        if tr["on"] == false {
            return false;
        }
        let id = tr["id"].as_str().unwrap_or("").to_string();
        let n = {
            let c = self.hits.entry(id.clone()).or_insert(0);
            *c += 1;
            *c
        };
        let every = tr["every"].as_u64().unwrap_or(1).max(1);
        if n % every != 0 || self.chance() >= tr["chance"].as_f64().unwrap_or(1.0) {
            return false;
        }
        let comp = d.comp().clone();
        let fx = tr["effect"].as_str().and_then(|e| comp_effects(&comp).into_iter().find(|f| f["id"] == e).cloned());
        let clip = tr["clip"].as_str().map(str::to_string).or_else(|| target_clip(d));
        let r = match tr["action"].as_str().unwrap_or("") {
            "reseed" => match &fx {
                Some(f) => d.run("effect.reseed", &json!({ "effect": f["id"] })),
                None => d.run("comp.set", &json!({ "comp": comp["id"], "seed": (self.chance() * 999_999.0) as i64 })),
            },
            "toggle" => match &fx {
                Some(f) => d.run("effect.set", &json!({ "effect": f["id"], "on": f["on"] == false })),
                None => Ok(Value::Null),
            },
            "gate" => match &fx {
                Some(f) => {
                    let fid = f["id"].as_str().unwrap_or("").to_string();
                    let hold = tr["hold"].as_f64().unwrap_or(4.0) / comp["fps"].as_f64().unwrap_or(30.0).max(1.0);
                    self.gates.retain(|(_, _, g)| *g != fid);
                    self.gates.push((Instant::now() + Duration::from_secs_f64(hold), id.clone(), fid.clone()));
                    d.run_merged("effect.set", &json!({ "effect": fid, "on": true }), &format!("gate:{id}"))
                }
                None => Ok(Value::Null),
            },
            "recipe" => {
                let list: Vec<&Value> = tr["recipes"].as_array().into_iter().flatten().collect();
                match (&clip, list.is_empty()) {
                    (Some(k), false) => d.run("recipe.apply", &json!({ "clip": k, "recipe": list[((n / every - 1) as usize) % list.len()] })),
                    _ => Ok(Value::Null),
                }
            }
            "take" => match &clip {
                Some(k) => d.run("clip.take", &json!({ "clip": k, "step": 1 })),
                None => Ok(Value::Null),
            },
            _ => Err("Resample triggers work in renders (on beats, bars, onsets or markers), not live.".into()),
        };
        r.is_ok()
    }

    /// Close gates whose hold is up and settle knob turns that have stopped (one undo step each). True when
    /// something is still waiting (keep ticking).
    pub fn tick(&mut self, d: &mut Doc) -> bool {
        let now = Instant::now();
        let (due, keep): (Vec<_>, Vec<_>) = self.gates.drain(..).partition(|(t, _, _)| *t <= now);
        self.gates = keep;
        for (_, tid, fid) in due {
            let _ = d.run_merged("effect.set", &json!({ "effect": fid, "on": false }), &format!("gate:{tid}"));
            d.end_merge();
        }
        if self.moved.is_some_and(|t| now.duration_since(t) > Duration::from_millis(400)) {
            self.moved = None;
            d.end_merge();
        }
        !self.gates.is_empty() || self.moved.is_some()
    }
}

/// The selected clip, else the top clip under the playhead (targetClip).
fn target_clip(d: &Doc) -> Option<String> {
    let comp = d.comp();
    let tracks = comp["tracks"].as_array()?;
    let all = || tracks.iter().flat_map(|t| t["clips"].as_array().into_iter().flatten());
    if let Some(sel) = d.selected.as_deref() {
        if all().any(|k| k["id"] == sel) {
            return Some(sel.to_string());
        }
    }
    let f = d.frame();
    tracks.iter().filter(|t| t["mute"] != true).flat_map(|t| t["clips"].as_array().into_iter().flatten()).find(|k| {
        let s = k["start"].as_f64().unwrap_or(0.0);
        f >= s && f < s + k["length"].as_f64().unwrap_or(0.0)
    })?["id"]
        .as_str()
        .map(str::to_string)
}

fn target_name(d: &Doc, t: &Value) -> String {
    let media = d.project["media"].as_array().cloned().unwrap_or_default();
    commands::target_def(d.comp(), t, &media).map_or_else(|| "that setting".into(), |def| def.label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_clock_gives_the_tempo_once_and_again_when_it_changes() {
        let mut c = ClockIn::default();
        // 120 BPM: a tick every 20833 us (with a little jitter). Nothing until a beat's worth is in.
        let mut t = 0u64;
        let mut got = vec![];
        for i in 0..96 {
            t += 20833 + if i % 2 == 0 { 40 } else { -40i64 as u64 };
            t = t.wrapping_add(0);
            if let Some(b) = c.tick(t) {
                got.push((i, b));
            }
        }
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].0 >= 23 && (got[0].1 - 120.0).abs() < 0.11, "{got:?}");
        // The sender speeds up to 140 BPM: the new tempo follows within a few beats, then holds.
        let mut last = 0.0;
        for _ in 0..144 {
            t += 17857;
            if let Some(b) = c.tick(t) {
                last = b;
            }
        }
        assert!((last - 140.0).abs() < 0.11, "{last}");
        // A pause, then the same tempo again: counted afresh, and not answered twice.
        t += 3_000_000;
        assert_eq!((0..60).filter_map(|_| { t += 17857; c.tick(t) }).count(), 0);
        assert_eq!(midi_transport(0xfa), Some(Transport::Start));
        assert_eq!(midi_transport(0xfc), Some(Transport::Stop));
        assert_eq!(midi_transport(0xf8), None);
        assert_eq!(Event::from_json(&json!({ "kind": "clock", "bpm": 128.0 })), Ok(Event::Tempo { bpm: 128.0 }));
        assert_eq!(Event::from_json(&json!({ "kind": "transport", "state": "stop" })), Ok(Event::Transport(Transport::Stop)));
        assert!(Event::from_json(&json!({ "kind": "transport" })).is_err());
    }

    #[test]
    fn midi_messages() {
        assert_eq!(midi_event(&[0xb0, 74, 127]), Some(Event::Cc { channel: 1, number: 74, value: 1.0 }));
        assert_eq!(midi_event(&[0x93, 36, 0]), Some(Event::Note { channel: 4, number: 36, on: false, value: 0.0 }));
        assert_eq!(midi_event(&[0xf8]), None);
    }

    #[test]
    fn osc_messages() {
        let msg = rosc::OscPacket::Bundle(rosc::OscBundle {
            timetag: rosc::OscTime { seconds: 0, fractional: 1 },
            content: vec![rosc::OscPacket::Message(rosc::OscMessage { addr: "/a".into(), args: vec![rosc::OscType::Float(0.25)] })],
        });
        let e = osc_events(&rosc::encoder::encode(&msg).unwrap());
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].value(), 0.25);
        assert_eq!(e[0].source(), json!({ "kind": "osc", "address": "/a" }));
    }
}
