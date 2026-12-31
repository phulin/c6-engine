//! Compact bitset primitives for O(1) plot flags, visibility, tech/civic sets,
//! and bitwise bulk operations (64 elements per CPU word).

use serde::{Deserialize, Serialize};

/// Inline 64-bit mask (players, promotions, flags).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BitMask64(pub u64);

impl BitMask64 {
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn bit(index: usize) -> Self {
        debug_assert!(index < 64);
        Self(1u64 << index)
    }

    #[inline]
    pub const fn contains(self, index: usize) -> bool {
        index < 64 && (self.0 & (1u64 << index)) != 0
    }

    #[inline]
    pub fn insert(&mut self, index: usize) -> bool {
        debug_assert!(index < 64);
        let mask = 1u64 << index;
        let was_set = (self.0 & mask) != 0;
        self.0 |= mask;
        !was_set
    }

    #[inline]
    pub fn remove(&mut self, index: usize) -> bool {
        debug_assert!(index < 64);
        let mask = 1u64 << index;
        let was_set = (self.0 & mask) != 0;
        self.0 &= !mask;
        was_set
    }

    #[inline]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub fn iter_ones(self) -> impl Iterator<Item = usize> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let tz = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(tz)
        })
    }
}

/// Inline 128-bit mask (technologies, civics, policies, buildings in a city).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BitMask128(pub u128);

impl BitMask128 {
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn contains(self, index: usize) -> bool {
        index < 128 && (self.0 & (1u128 << index)) != 0
    }

    #[inline]
    pub fn insert(&mut self, index: usize) -> bool {
        debug_assert!(index < 128);
        let mask = 1u128 << index;
        let was_set = (self.0 & mask) != 0;
        self.0 |= mask;
        !was_set
    }

    #[inline]
    pub fn remove(&mut self, index: usize) -> bool {
        debug_assert!(index < 128);
        let mask = 1u128 << index;
        let was_set = (self.0 & mask) != 0;
        self.0 &= !mask;
        was_set
    }

    #[inline]
    pub const fn is_superset(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    #[inline]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub fn iter_ones(self) -> impl Iterator<Item = usize> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let tz = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(tz)
        })
    }
}

/// Three words cover the promotion and unit catalogs without heap allocation.
/// The original single-word encoding remains readable in JSON checkpoints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct BitMask192([u64; 3]);

impl<'de> Deserialize<'de> for BitMask192 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Words([u64; 3]),
            Legacy(u64),
        }
        if !d.is_human_readable() {
            return <[u64; 3]>::deserialize(d).map(Self);
        }
        Ok(match Repr::deserialize(d)? {
            Repr::Words(words) => Self(words),
            Repr::Legacy(lo) => Self([lo, 0, 0]),
        })
    }
}

impl From<BitMask128> for BitMask192 {
    #[inline]
    fn from(mask: BitMask128) -> Self {
        Self([mask.0 as u64, (mask.0 >> 64) as u64, 0])
    }
}

impl BitMask192 {
    pub const CAPACITY: usize = 192;

    pub fn iter_ones(self) -> impl Iterator<Item = usize> {
        self.0
            .into_iter()
            .enumerate()
            .flat_map(|(i, word)| BitMask64(word).iter_ones().map(move |bit| i * 64 + bit))
    }

    pub fn count(&self) -> u32 {
        self.0.iter().map(|v| v.count_ones()).sum()
    }

    #[inline]
    pub fn contains(&self, index: usize) -> bool {
        index < 192 && self.0[index / 64] & (1 << (index % 64)) != 0
    }

    #[inline]
    pub fn insert(&mut self, index: usize) -> bool {
        let new = !self.contains(index);
        self.0[index / 64] |= 1 << (index % 64);
        new
    }

    #[inline]
    pub fn union_with(&mut self, other: &Self) {
        for (word, mask) in self.0.iter_mut().zip(other.0) {
            *word |= mask;
        }
    }

    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        (self.0[0] & other.0[0]) | (self.0[1] & other.0[1]) | (self.0[2] & other.0[2]) != 0
    }
}

/// Dense variable-length bitset backed by `Vec<u64>` (used for board plots:
/// hills, visibility, discovery, city territory).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitSet {
    words: Vec<u64>,
    len: usize,
}

impl BitSet {
    #[inline]
    pub fn new(len: usize) -> Self {
        Self {
            words: vec![0u64; len.div_ceil(64)],
            len,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Extend the range without changing membership.
    pub fn grow(&mut self, len: usize) {
        if len > self.len {
            self.words.resize(len.div_ceil(64), 0);
            self.len = len;
        }
    }

    /// False for sets over different ranges.
    pub fn is_subset(&self, of: &Self) -> bool {
        self.len == of.len && self.words.iter().zip(&of.words).all(|(a, b)| a & !b == 0)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn clear(&mut self) {
        self.words.fill(0);
    }

    #[inline]
    pub fn contains(&self, index: usize) -> bool {
        index < self.len && (self.words[index >> 6] & (1u64 << (index & 63))) != 0
    }

    #[inline]
    pub fn insert(&mut self, index: usize) -> bool {
        debug_assert!(index < self.len);
        let word = &mut self.words[index >> 6];
        let mask = 1u64 << (index & 63);
        let was = (*word & mask) != 0;
        *word |= mask;
        !was
    }

    #[inline]
    pub fn remove(&mut self, index: usize) -> bool {
        debug_assert!(index < self.len);
        let word = &mut self.words[index >> 6];
        let mask = 1u64 << (index & 63);
        let was = (*word & mask) != 0;
        *word &= !mask;
        was
    }

    #[inline]
    pub fn union_with(&mut self, other: &Self) {
        debug_assert_eq!(self.words.len(), other.words.len());
        for (dst, &src) in self.words.iter_mut().zip(&other.words) {
            *dst |= src;
        }
    }

    /// Replace a same-sized mask and visit only the bits that changed
    /// in either direction, including on a snapshot rollback.
    pub fn replace_diff(&mut self, other: &Self, mut changed: impl FnMut(usize)) {
        assert_eq!(self.len, other.len);
        let differences = self.words.iter_mut().zip(&other.words).map(|(dst, &src)| {
            let diff = *dst ^ src;
            *dst = src;
            diff
        });
        Self::indices(differences).for_each(&mut changed);
    }

    /// Unions `other` into `self` and invokes `on_new(index)` for every bit newly set.
    #[inline]
    pub fn union_diff(&mut self, other: &Self, mut on_new: impl FnMut(usize)) {
        debug_assert_eq!(self.words.len(), other.words.len());
        for (wi, (dst, &src)) in self.words.iter_mut().zip(&other.words).enumerate() {
            let mut added = src & !*dst;
            *dst |= src;
            let base = wi << 6;
            while added != 0 {
                let tz = added.trailing_zeros() as usize;
                on_new(base + tz);
                added &= added - 1;
            }
        }
    }

    #[inline]
    pub fn count_ones(&self) -> u32 {
        self.words.iter().map(|w| w.count_ones()).sum()
    }

    #[inline]
    pub fn iter_ones(&self) -> impl Iterator<Item = usize> + '_ {
        Self::indices(self.words.iter().copied())
    }

    /// Enumerate set bits shared by two masks, without allocating a temporary bitset.
    #[inline]
    pub fn intersection<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = usize> + 'a {
        Self::indices(self.words.iter().zip(&other.words).map(|(&a, &b)| a & b))
    }

    /// Members of this set absent from the other, without a temporary mask.
    #[inline]
    pub fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = usize> + 'a {
        debug_assert_eq!(self.len, other.len);
        Self::indices(self.words.iter().zip(&other.words).map(|(&a, &b)| a & !b))
    }

    #[inline]
    fn indices(words: impl Iterator<Item = u64>) -> impl Iterator<Item = usize> {
        words.enumerate().flat_map(|(wi, w)| {
            let base = wi << 6;
            let mut bits = w;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(base + tz)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitset_ops_and_diff() {
        let mut a = BitSet::new(130);
        let mut b = BitSet::new(130);
        assert!(a.insert(0));
        assert!(!a.insert(0));
        assert!(a.insert(65));
        assert!(b.insert(65));
        assert!(b.insert(129));
        assert_eq!(a.intersection(&b).collect::<Vec<_>>(), [65]);
        let mut added = Vec::new();
        a.union_diff(&b, |i| added.push(i));
        assert_eq!(added, vec![129]);
        assert_eq!(a.iter_ones().collect::<Vec<_>>(), vec![0, 65, 129]);
        assert!(a.remove(65));
        assert_eq!(a.count_ones(), 2);
    }
}
