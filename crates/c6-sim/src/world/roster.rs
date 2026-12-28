//! XP2 random city-state resolution for player slots and count-only setups.
use c6_core::{BitMask64, StockRng};
use c6_rules::CityState;
pub use c6_rules::CityStatePool;

#[derive(Clone, Copy, Debug, Default)]
pub struct CityStateSelection<'a> {
    /// Empty selects CITY_STATE_COUNT. Otherwise these are configured minor
    /// slots in player order, with None and trailing slots resolved at random.
    pub seats: &'a [Option<CityState>],
    /// Only the random pool is filtered.
    pub excluded: &'a [CityState],
    pub pool: CityStatePool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CityStateSelectionError {
    TooManySeats,
    Duplicate(CityState),
    Unavailable(CityState),
}

impl CityStateSelection<'_> {
    pub(super) fn resolve(
        self,
        count: usize,
        rng: &mut StockRng,
    ) -> Result<Vec<CityState>, CityStateSelectionError> {
        use CityStateSelectionError::*;
        if self.seats.len() > count {
            return Err(TooManySeats);
        }
        let mut used = BitMask64::EMPTY;
        let mut candidates: Vec<_> = self.pool.identities().collect();
        for &city in self.seats.iter().flatten() {
            if !candidates.contains(&city) {
                return Err(Unavailable(city));
            }
            if used.contains(city as usize) {
                return Err(Duplicate(city));
            }
            used.insert(city as usize);
        }
        candidates.retain(|&city| !used.contains(city as usize) && !self.excluded.contains(&city));
        // RandomCityStates shuffles once before walking the configured slots,
        // even when none needs a random draw. Exhausted random slots close.
        if count > 0 && self.seats.is_empty() {
            // No configured slots consume the first, random-resolution pool.
            // The later CITY_STATE_COUNT resolver adds participants by
            // shuffling a fresh copy in definition order.
            rng.shuffle(&mut candidates.clone());
        }
        rng.shuffle(&mut candidates);
        let mut available = candidates.into_iter();
        Ok((0..count)
            .filter_map(|i| {
                self.seats
                    .get(i)
                    .copied()
                    .flatten()
                    .or_else(|| available.next())
            })
            .collect())
    }
}
