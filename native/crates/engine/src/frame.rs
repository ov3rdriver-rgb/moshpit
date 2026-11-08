//! Frames: RGBA8, straight (not premultiplied) alpha, row-major, 4 bytes per pixel — as the TypeScript engine.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Frame {
    /// A transparent frame.
    pub fn new(width: usize, height: usize) -> Frame {
        Frame { width, height, data: vec![0; width * height * 4] }
    }
    pub fn from_data(width: usize, height: usize, data: Vec<u8>) -> Frame {
        assert_eq!(data.len(), width * height * 4, "frame data size");
        Frame { width, height, data }
    }
    pub fn len(&self) -> usize {
        self.width * self.height
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The pixel at index `i` as the little-endian u32 the TypeScript engine's Uint32Array views read (0xAABBGGRR).
    #[inline]
    pub fn px(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.data[i * 4..i * 4 + 4].try_into().unwrap())
    }
    #[inline]
    pub fn set_px(&mut self, i: usize, v: u32) {
        self.data[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    /// All pixels as u32 (0xAABBGGRR).
    pub fn to_u32(&self) -> Vec<u32> {
        self.data.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
    }
    pub fn from_u32(width: usize, height: usize, px: &[u32]) -> Frame {
        let mut data = Vec::with_capacity(px.len() * 4);
        for v in px {
            data.extend_from_slice(&v.to_le_bytes());
        }
        Frame { width, height, data }
    }
}

/// A value stored into a Uint8ClampedArray: NaN is 0, clamped to 0–255, rounded half to even.
#[inline]
pub fn u8c(v: f64) -> u8 {
    if v.is_nan() || v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        // Round half to even by adding and taking away 2^52 (exact in IEEE doubles, and one add on any x86-64,
        // where round_ties_even is a library call without SSE4.1).
        const M: f64 = 4503599627370496.0;
        ((v + M) - M) as u8
    }
}
