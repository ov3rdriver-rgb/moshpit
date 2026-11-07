//! The engine's randomness, bit-exact with packages/engine/src/rng.ts: mulberry32 seeded by an FNV-1a hash of
//! "<projectSeed>:<seedKey>[:<seedIndex>]", so a seed gives the same look in both engines.

use model::jsnum::to_js_string;

/// mulberry32: a 32-bit state, one f64 in [0, 1) per call.
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(seed)
    }
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

/// FNV-1a, 32-bit, over UTF-16 code units (JavaScript's charCodeAt).
pub fn hash_str(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for c in s.encode_utf16() {
        h = (h ^ c as u32).wrapping_mul(16777619);
    }
    h
}

/// Per-instance RNG. seedIndex 0 (stills, fixed seeds) keeps the legacy two-part string.
pub fn instance_rng(project_seed: f64, seed_key: &str, seed_index: f64) -> Rng {
    let s = if seed_index != 0.0 && !seed_index.is_nan() {
        format!("{}:{}:{}", to_js_string(project_seed), seed_key, to_js_string(seed_index))
    } else {
        format!("{}:{}", to_js_string(project_seed), seed_key)
    };
    Rng::new(hash_str(&s))
}

pub fn base_mix_rng(project_seed: f64) -> Rng {
    Rng::new(hash_str(&format!("{}:base", to_js_string(project_seed))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulberry32_matches_javascript() {
        // mulberry32(1)() in JavaScript.
        let mut r = Rng::new(1);
        assert_eq!(r.next(), 0.6270739405881613);
        assert_eq!(r.next(), 0.002735721180215478);
        assert_eq!(Rng::new(3_000_000_000).next(), 0.7568875285796821);
        assert_eq!(hash_str("4417:0:rgb"), hash_str("4417:0:rgb"));
        assert_eq!(hash_str(""), 2166136261);
        assert_eq!(hash_str("a"), 0xe40c292c);
    }
}
