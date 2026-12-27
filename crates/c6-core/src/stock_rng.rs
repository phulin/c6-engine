//! Gathering Storm synchronized random draws. Each call advances exactly
//! once, even for a zero limit. Omitting a choice is a caller decision.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockRng {
    seed: u32,
    calls: u32,
}

impl StockRng {
    /// The game configuration holds an unsigned 32-bit seed.
    pub const fn from_seed(seed: u64) -> Self {
        Self {
            seed: seed as u32,
            calls: 0,
        }
    }

    pub const fn seed(&self) -> u32 {
        self.seed
    }
    pub const fn call_count(&self) -> u32 {
        self.calls
    }

    /// XP2 Random::Get accepts a 16-bit range. Conversion happens before
    /// scaling, so 65536 wraps to zero, and even a singleton advances.
    #[inline]
    pub fn below(&mut self, bound: u32) -> u32 {
        self.advance();
        ((self.seed >> 16) * u32::from(bound as u16)) >> 16
    }

    /// Consume a synchronized choice whose display result is not stored.
    #[inline]
    pub fn advance(&mut self) {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        self.calls = self.calls.wrapping_add(1);
    }

    #[inline]
    pub fn draw_index(&mut self, len: usize) -> usize {
        assert!(len > 0);
        self.below(len as u32) as usize
    }

    /// Lua MapUtilities.GetShuffledCopyOfTable removes its chosen item and
    /// preserves the order of everything left in the pool. Rotating each
    /// selected prefix has this effect without copying the whole table.
    pub fn shuffle_table<T>(&mut self, values: &mut [T]) {
        for start in 0..values.len() {
            let offset = self.draw_index(values.len() - start);
            values[start..=start + offset].rotate_right(1);
        }
    }

    /// XP2 ShuffleArray visits the remaining suffix from left to right,
    /// including the final singleton.
    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for start in 0..values.len() {
            let offset = self.draw_index(values.len() - start);
            values.swap(start, start + offset);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_draws_use_the_high_word_after_advancing_and_a_u16_range() {
        for (seed, expected, last) in [
            (0, [0, 0, 7, 83, 3497, 0, 0, 8012, 147], 2941955441),
            (1, [0, 0, 1, 76, 63818, 0, 0, 6132, 161], 3210001534),
            (
                u32::MAX as u64,
                [0, 0, 1, 90, 8712, 0, 0, 9892, 134],
                2673909348,
            ),
        ] {
            let mut rng = StockRng::from_seed(seed);
            assert_eq!(rng, StockRng::from_seed((1 << 32) | seed));
            let draws = [0, 1, 12, 100, 65535, 65536, 65537, 10000, 216].map(|n| rng.below(n));
            assert_eq!(draws, expected);
            assert_eq!((rng.seed(), rng.call_count()), (last, 9));
        }
    }

    #[test]
    fn map_setup_uses_the_configured_seed_and_stable_table_removal() {
        let mut streams = crate::RngStreams::new(42, 42);
        let mut other = crate::RngStreams::new(123, (1 << 32) + 42);
        let mut a = [0, 1, 2, 3, 4, 5, 6, 7];
        let mut b = a;
        streams.map.shuffle_table(&mut a);
        assert_eq!(a, [6, 5, 4, 7, 2, 1, 3, 0]);
        assert_eq!(
            (streams.map.seed(), streams.map.call_count()),
            (3884214914, 8)
        );
        other.map.shuffle_table(&mut b);
        assert_eq!(a, b);
        assert_eq!(streams.gameplay, StockRng::from_seed(42));
        let mut c = [0, 1, 2, 3, 4, 5, 6, 7];
        streams.gameplay.shuffle(&mut c);
        assert_ne!(c, a);
        assert_eq!(streams.map, streams.gameplay);
        streams.map.shuffle_table::<usize>(&mut []);
        assert_eq!(streams.map, streams.gameplay);
    }

    #[test]
    fn stock_shuffle_includes_final_draw() {
        let mut rng = StockRng::from_seed(42);
        rng.shuffle::<u8>(&mut []);
        let mut items = [0, 1, 2, 3, 4, 5, 6, 7];
        rng.shuffle(&mut items);
        assert_eq!(items, [6, 0, 1, 7, 2, 4, 3, 5]);
        assert_eq!((rng.seed(), rng.call_count()), (3884214914, 8));
        let mut one = rng;
        assert_eq!(one.draw_index(1), 0);
        rng.shuffle(&mut [1]);
        assert_eq!(one, rng);
    }
}
