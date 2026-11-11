//! Commands only the native app has (TypeScript's registry doesn't list them, and the Electron app ignores what
//! they write): the comp's look.

use crate::doc::*;
use crate::js::*;
use crate::*;
use modulate::look::KNOBS;
use serde_json::{Value, json};

pub(crate) fn register(r: &mut Reg) {
    r.def(
        "look.set",
        "Set knobs of a comp's look, each 0–1: react, chaos, wet (dry/wet), trails, heat, bright, decay, eqLo, eqHi. null puts a knob back to its default.",
        vec![str_("comp", "Comp id"), json_("set", "Knob values", "{react?, chaos?, wet?, trails?, heat?, bright?, decay?, eqLo?, eqHi?}")],
        |p, a| {
            let ci = comp_ix(p, s(a, "comp"))?;
            let Some(knobs) = a["set"].as_object() else { return fail("look.set: \"set\" must be an object of knob values.") };
            for (k, v) in knobs {
                if !KNOBS.iter().any(|x| x.key == k) {
                    return fail(format!("look.set: no knob \"{k}\" (react, chaos, wet, trails, heat, bright, decay, eqLo, eqHi)."));
                }
                if !v.is_null() && !v.as_f64().is_some_and(f64::is_finite) {
                    return fail(format!("look.set: \"{k}\" must be a number 0–1 or null."));
                }
            }
            let c = &mut comps_mut(p)[ci];
            if given(c, "look").is_none() {
                set(c, "look", json!({}));
            }
            let look = c["look"].as_object_mut().unwrap();
            for (k, v) in knobs {
                match v.as_f64() {
                    Some(x) => {
                        look.insert(k.clone(), engine::params::num_value((x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0));
                    }
                    None => {
                        look.remove(k);
                    }
                }
            }
            // A look at every default is no look: the comp renders (and saves) as before.
            let defaults = KNOBS.iter().all(|k| look.get(k.key).and_then(Value::as_f64).is_none_or(|v| (v - k.default).abs() < 1e-9));
            if defaults {
                del(c, "look");
            }
            Ok(None)
        },
    );
}
