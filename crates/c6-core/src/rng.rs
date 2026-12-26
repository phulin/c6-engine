//! Fast deterministic PRNG (Xoshiro256**) with explicit separated streams
//! for gameplay, map generation, and policy seeding.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        let mut sm = seed;
        let mut next_sm = || {
            sm = sm.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        let mut s = [next_sm(), next_sm(), next_sm(), next_sm()];
        if s == [0, 0, 0, 0] {
            s[0] = 1;
        }
        Self { s }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform integer in `0..bound`. Returns `0` if `bound == 0`.
    #[inline]
    pub fn below(&mut self, bound: u32) -> u32 {
        if bound <= 1 {
            return 0;
        }
        // Lemire's fast unbiased range reduction.
        let mut m = (self.next_u64() as u32 as u64) * (bound as u64);
        let mut l = m as u32;
        if l < bound {
            let t = bound.wrapping_neg() % bound;
            while l < t {
                m = (self.next_u64() as u32 as u64) * (bound as u64);
                l = m as u32;
            }
        }
        (m >> 32) as u32
    }

    /// A gameplay choice that consumes a roll even in a singleton pool.
    #[inline]
    pub fn draw_index(&mut self, len: usize) -> usize {
        assert!(len > 0 && len <= u32::MAX as usize);
        if len == 1 {
            self.next_u64();
            0
        } else {
            self.below(len as u32) as usize
        }
    }

    /// Inclusive integer in `low..=high`.
    #[inline]
    pub fn range_inclusive(&mut self, low: i32, high: i32) -> i32 {
        debug_assert!(low <= high);
        let span = (high as i64 - low as i64 + 1) as u32;
        low + self.below(span) as i32
    }

    #[inline]
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.below((i + 1) as u32) as usize;
            slice.swap(i, j);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngStreams {
    pub gameplay: Rng,
    pub map: Rng,
    pub policy: Rng,
}

impl RngStreams {
    pub fn new(gameplay_seed: u64, map_seed: u64) -> Self {
        Self {
            gameplay: Rng::from_seed(gameplay_seed ^ 0x1111_2222_3333_4444),
            map: Rng::from_seed(map_seed ^ 0x5555_6666_7777_8888),
            policy: Rng::from_seed(gameplay_seed ^ 0x9999_aaaa_bbbb_cccc),
        }
    }
}
