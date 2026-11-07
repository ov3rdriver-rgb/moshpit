//! Numbers the way JavaScript writes them: `30`, not `30.0`. The TypeScript app reads either, but files the
//! native app writes should look like the ones it always wrote.

use serde::Serializer;

/// True when `v` prints as an integer in JavaScript (and fits in an i64 exactly).
pub fn is_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0
}

pub fn ser<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if is_int(*v) {
        s.serialize_i64(*v as i64)
    } else if v.is_finite() {
        s.serialize_f64(*v)
    } else {
        // JSON.stringify writes NaN and the infinities as null.
        s.serialize_none()
    }
}

pub fn ser_opt<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => ser(v, s),
        None => s.serialize_none(),
    }
}

/// JavaScript's `String(n)` for the numbers seeds and keys are made of. Integers print without a point;
/// other values use the shortest round-trip form, as JavaScript does for everyday magnitudes.
pub fn to_js_string(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let a = v.abs();
    if (1e-6..1e21).contains(&a) {
        if is_int(v) {
            return format!("{}", v as i64);
        }
        return format!("{v}");
    }
    // Exponent form: JavaScript writes 1e+21, 1.5e-7.
    let s = format!("{v:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::to_js_string;

    #[test]
    fn js_strings() {
        assert_eq!(to_js_string(4417.0), "4417");
        assert_eq!(to_js_string(-3.0), "-3");
        assert_eq!(to_js_string(0.5), "0.5");
        assert_eq!(to_js_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(to_js_string(1e21), "1e+21");
        assert_eq!(to_js_string(1.5e-7), "1.5e-7");
        assert_eq!(to_js_string(-0.0), "0");
    }
}
