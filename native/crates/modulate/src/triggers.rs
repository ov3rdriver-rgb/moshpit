//! Triggers (triggers.ts): events (audio onsets, beats, bars, markers) that reseed, toggle or gate an effect,
//! step a clip through recipes or its takes, or resample a clip's output back into its sources. Worked out from
//! the frame, so any frame renders the same on its own.

use crate::sampler::FeatureSampler;
use crate::types::*;
use engine::rng::{Rng, hash_str};
use engine::still::{Still, apply_recipe, recipes};
use model::SeedMode;
use model::jsnum::to_js_string;
use model::types::js_round;
use model::{EffectInstance, Obj};

/// The most hits a resample chain looks back through (each renders the clip once more).
pub const RESAMPLE_DEPTH: usize = 4;

fn event_times(tr: &Trigger, comp: &Comp, tempo: &Tempo, markers: &[Marker], s: Option<&dyn FeatureSampler>, up_to: f64) -> Vec<f64> {
    match tr.source.as_str() {
        "midi note" | "osc" => vec![],
        "marker" => {
            let mut v: Vec<f64> = markers.iter().map(|m| m.frame / comp.fps).filter(|t| *t <= up_to).collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v
        }
        "onset" | "kick" | "snare" | "hat" | "downbeat" => {
            let track = tr.track.clone().or_else(|| comp.audio.iter().find(|a| !a.clips.is_empty()).map(|a| a.id.clone()));
            match (track, s) {
                (Some(t), Some(s)) if tr.source == "onset" => s.onsets(&t).into_iter().filter(|x| *x <= up_to).collect(),
                // Detected kicks, snares, hats or bars of the track's sound.
                (Some(t), Some(s)) => s.hits(&t, &tr.source).into_iter().filter(|x| *x <= up_to).collect(),
                _ => vec![],
            }
        }
        src => {
            let step = (60.0 / tempo.bpm) * (if src == "bar" { tempo.beats_per_bar } else { 1.0 });
            let mut out = Vec::new();
            let mut t = tempo.offset - (tempo.offset / step).floor() * step;
            while t <= up_to + 1e-9 {
                out.push(t);
                t += step;
            }
            out
        }
    }
}

/// Comp frames of the hits (fired events) up to `frame`, ascending.
pub fn trigger_hits(tr: &Trigger, comp: &Comp, frame: f64, tempo: &Tempo, markers: &[Marker], s: Option<&dyn FeatureSampler>) -> Vec<f64> {
    let every = js_round(tr.every).max(1.0) as usize;
    event_times(tr, comp, tempo, markers, s, (frame + 0.5) / comp.fps)
        .into_iter()
        .enumerate()
        .map(|(i, t)| (js_round(t * comp.fps), i + 1))
        .filter(|(f, k)| {
            *f <= frame
                && k % every == 0
                && (tr.chance >= 1.0 || Rng::new(hash_str(&format!("{}:{}:{k}", to_js_string(comp.seed), tr.id))).next() < tr.chance)
        })
        .map(|(f, _)| f)
        .collect()
}

/// Apply a comp's triggers at `frame`, in place. Returns true if anything changed.
pub fn apply_triggers(out: &mut Comp, frame: f64, tempo: &Tempo, markers: &[Marker], s: Option<&dyn FeatureSampler>) -> bool {
    let mut changed = false;
    let triggers = out.triggers.clone();
    for tr in triggers.iter().filter(|t| t.on) {
        let hits = trigger_hits(tr, out, frame, tempo, markers, s);
        let n = hits.len();
        if matches!(tr.action.as_str(), "recipe" | "resample" | "take") {
            let Some(clip) = out.clip_mut(tr.clip.as_deref().unwrap_or("")) else { continue };
            // Recipes replace a clip's chain: graph clips keep their graph.
            if n == 0 || (tr.action == "recipe" && clip.graph.is_some()) {
                continue;
            }
            match tr.action.as_str() {
                "take" => {
                    if clip.takes.is_empty() {
                        continue;
                    }
                    let len = clip.takes.len() as i64;
                    let at = clip.seed.and_then(|s| clip.takes.iter().position(|t| *t == s)).map(|i| i as i64).unwrap_or(-1);
                    clip.seed = Some(clip.takes[(((at + n as i64) % len + len) % len) as usize]);
                }
                "recipe" => {
                    let list: Vec<&String> = tr.recipes.iter().flatten().filter(|r| recipes().iter().any(|(n, _)| n == r)).collect();
                    if list.is_empty() {
                        continue;
                    }
                    let Ok(r) = apply_recipe(&Still::default(), list[(n - 1) % list.len()]) else { continue };
                    clip.kind = "mosh".into();
                    clip.base = r.clip.base;
                    let id = clip.id.clone();
                    clip.chain = r
                        .clip
                        .chain
                        .into_iter()
                        .enumerate()
                        .map(|(i, fx)| EffectInstance {
                            id: format!("{id}:r{i}"),
                            seed_key: Some(format!("{id}:{}", fx.seed_key.as_deref().unwrap_or("undefined"))),
                            ..fx
                        })
                        .collect();
                }
                _ => {
                    clip.kind = "mosh".into();
                    let Some(last) = hits.iter().filter(|h| **h < frame).last() else { continue };
                    clip.resample_from = Some(*last);
                }
            }
            changed = true;
            continue;
        }
        let Some(fx) = out.effects_mut().into_iter().find(|f| Some(&f.id) == tr.effect.as_ref()) else { continue };
        match tr.action.as_str() {
            "reseed" => fx.seed_mode = SeedMode { kind: "index".into(), n: None, i: Some(n as f64 + 1.0), extra: Obj::new() },
            "toggle" => fx.on = if n % 2 == 0 { fx.on } else { !fx.on },
            _ => fx.on = n > 0 && frame - hits[n - 1] < tr.hold.unwrap_or(4.0).max(1.0),
        }
        changed = true;
    }
    changed
}
