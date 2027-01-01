//! City religious pressure and follower apportionment. Entries retain first
//! arrival order because XP2 awards equal remainders to the later entry.
use crate::state::City;
use c6_core::{EntityId, ReligionId};

/// The Prophet designates a location before a religion exists. The city at
/// those coordinates can change while a human defers the choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReligionProgress {
    pub holy_plot: Option<c6_core::PlotId>,
    pub prophet: Option<c6_rules::great_people::IndividualId>,
    pub founded_turn: Option<u32>,
    pub unspent_beliefs: u8,
    /// ReligionScreen lists filled classes in acquisition order.
    pub belief_order: [Option<c6_rules::BeliefKind>; 4],
    pub pantheon_notification: bool,
}

impl crate::state::Religion {
    pub fn belief(&self, class: c6_rules::BeliefKind) -> Option<c6_core::BeliefId> {
        use c6_rules::BeliefKind::*;
        match class {
            Follower => self.follower_belief.into_option(),
            Founder => self.founder_belief.into_option(),
            Enhancer => self.enhancer,
            Worship => self.worship,
            Pantheon => None,
        }
    }

    pub(in crate::state) fn update_order(&self, order: &mut [Option<c6_rules::BeliefKind>; 4]) {
        use c6_rules::BeliefKind::*;
        let previous = *order;
        *order = [None; 4];
        let mut next = 0;
        for class in previous
            .into_iter()
            .flatten()
            .chain([Follower, Founder, Worship, Enhancer])
        {
            if self.belief(class).is_some() && !order.contains(&Some(class)) {
                order[next] = Some(class);
                next += 1;
            }
        }
    }

    pub fn belief_count(&self) -> u8 {
        u8::from(self.follower_belief.is_some())
            + u8::from(self.founder_belief.is_some())
            + u8::from(self.worship.is_some())
            + u8::from(self.enhancer.is_some())
    }
}

const PER_CITIZEN: i32 = 50 * 256;
const FOUNDING: i32 = 200 * 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CityFaith {
    pub religion: ReligionId,
    pub pressure_q8: i32,
    pub initiated: bool,
}

impl CityFaith {
    fn new(religion: ReligionId, pressure_q8: i32) -> Self {
        Self {
            religion,
            pressure_q8,
            initiated: false,
        }
    }
}

/// Transfer copies City::Religion before the old governor leaves. The
/// new governor contributes separately. Citadel uses setters, while the
/// pressure, combat and promotion counters accumulate on each transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InheritedReligion {
    pub pressure_percent: i32,
    pub combat_strength: i32,
    pub promotions: u8,
    pub protected: bool,
    pub full_heal: bool,
}

impl City {
    pub(in crate::state) fn inherit_religion(&mut self, owner: &crate::state::Player) {
        use c6_rules::{GovernorKind as G, GovernorPromotion::*};
        if owner.governor_assignments[G::Moksha as usize] != self.id
            || !owner.is_established(G::Moksha)
        {
            return;
        }
        let active = |promotion| owner.has_established_promotion(self.id, promotion);
        let inherited = &mut self.inherited_religion;
        inherited.pressure_percent += G::BISHOP_PRESSURE_PERCENT;
        if active(GrandInquisitor) {
            inherited.combat_strength += G::GRAND_INQUISITOR_STRENGTH;
        }
        inherited.promotions = inherited
            .promotions
            .saturating_add(u8::from(active(PatronSaint)));
        inherited.protected |= active(CitadelOfGod);
        // Laying On of Hands contributes 100 HP per application. Only
        // the religious heal belongs to the copied component.
        inherited.full_heal |= active(LayingOnOfHands);
    }

    pub fn initiated(&self, religion: ReligionId) -> bool {
        self.faiths
            .iter()
            .any(|e| e.religion == religion && e.initiated)
    }

    /// The reward belongs to this pressure entry. A competing majority
    /// leaves the flag intact while complete removal drops it with the row.
    pub fn initiate_majority(&mut self) -> Option<ReligionId> {
        let religion = self.majority_religion()?;
        let first = !self.initiated(religion);
        self.set_initiated(religion);
        first.then_some(religion)
    }

    /// The city-change signal can cause a second conversion. Mark the row
    /// that triggered this callback, provided it is still present.
    pub fn set_initiated(&mut self, religion: ReligionId) {
        if let Some(row) = self.faiths.iter_mut().find(|e| e.religion == religion) {
            row.initiated = true;
        }
    }

    pub fn pressure_q8(&self, religion: ReligionId) -> i32 {
        self.faiths
            .iter()
            .find(|e| e.religion == religion)
            .map_or(0, |e| e.pressure_q8)
    }

    pub fn add_religion_pressure(&mut self, religion: ReligionId, whole: i32) {
        self.add_pressure_q8(religion, whole.saturating_mul(256));
    }

    pub fn add_pressure_q8(&mut self, religion: ReligionId, amount: i32) {
        if amount < 0 {
            return;
        }
        let next = if let Some(entry) = self.faiths.iter_mut().find(|e| e.religion == religion) {
            entry.pressure_q8 = entry.pressure_q8.saturating_add(amount);
            entry.pressure_q8
        } else {
            self.faiths.push(CityFaith::new(religion, amount));
            amount
        };
        if next > 0 {
            self.update_majority();
        } else {
            self.ensure_pressure();
        }
    }

    pub fn remove_pressure_q8(&mut self, religion: ReligionId, amount: i32) {
        self.faiths.retain_mut(|e| {
            let id = &e.religion;
            let n = &mut e.pressure_q8;
            if *id == religion {
                *n = n.saturating_sub(amount.max(0));
            }
            *n > 0
        });
        self.ensure_pressure();
    }

    fn ensure_pressure(&mut self) {
        if self.population > 0 && self.faiths.iter().all(|e| e.pressure_q8 <= 0) {
            self.faiths.clear();
            self.faiths
                .push(CityFaith::new(ReligionId::NONE, PER_CITIZEN));
        }
        self.update_majority();
    }

    /// Secular pressure survives both proselytization and religious founding.
    pub fn remove_other_religions(&mut self, religion: ReligionId, percent: i32) {
        let keep = i64::from(100 - percent.clamp(0, 100));
        self.faiths.retain_mut(|e| {
            let id = &e.religion;
            let n = &mut e.pressure_q8;
            if id.is_none() || *id == religion {
                return true;
            }
            *n = (i64::from(*n) * keep / 100) as i32;
            keep > 0
        });
        self.update_majority();
    }

    pub fn pressure_needed_q8(&self, religion: ReligionId) -> i32 {
        let pop = i64::from(self.population);
        if pop == 0 {
            return 0;
        }
        let total = self
            .faiths
            .iter()
            .map(|e| i64::from(e.pressure_q8))
            .sum::<i64>();
        (total * ((pop + 1) / 2 * 2) / pop + 256 - i64::from(self.pressure_q8(religion)))
            .clamp(0, i64::from(i32::MAX)) as i32
    }

    pub fn found_religion(&mut self, religion: ReligionId) {
        self.apply_founding_pressure(religion);
        self.initiate_majority();
    }

    pub fn apply_founding_pressure(&mut self, religion: ReligionId) {
        self.remove_other_religions(religion, 100);
        let amount = FOUNDING
            .saturating_mul(i32::from(self.population))
            .max(self.pressure_needed_q8(religion));
        self.add_pressure_q8(religion, amount);
    }

    pub(in crate::state) fn set_population(&mut self, population: u16) {
        let previous = std::mem::replace(&mut self.population, population);
        self.population_pressure(previous);
    }

    pub(in crate::state) fn population_pressure(&mut self, previous: u16) {
        if self.population > previous {
            let faith = self.majority_religion().unwrap_or(ReligionId::NONE);
            self.add_pressure_q8(faith, PER_CITIZEN * i32::from(self.population - previous));
        } else if self.population < previous {
            self.ensure_pressure();
        }
    }

    pub(crate) fn follower_religions(
        &self,
        owner: &crate::state::Player,
    ) -> impl Iterator<Item = ReligionId> + '_ {
        let all = matches!(
            owner.leader,
            Some(c6_rules::Leader::Gandhi | c6_rules::Leader::Chandragupta)
        );
        let majority = if all { None } else { self.majority_religion() };
        majority.into_iter().chain(
            self.faiths
                .iter()
                .take(if all { self.faiths.len() } else { 0 })
                .filter(|e| e.religion.is_some() && self.followers(e.religion) != 0)
                .map(|e| e.religion),
        )
    }

    pub fn followers(&self, religion: ReligionId) -> u16 {
        if let Some((leader, count)) = self.majority
            && religion == leader
        {
            return count;
        }
        let Some(i) = self.faiths.iter().position(|e| e.religion == religion) else {
            return if religion.is_none() && self.faiths.is_empty() {
                self.population
            } else {
                0
            };
        };
        let total = self.faiths.iter().map(|e| i64::from(e.pressure_q8)).sum();
        allocation(&self.faiths, i, self.population, total).0 as u16
    }

    pub fn majority_religion(&self) -> Option<ReligionId> {
        self.majority.map(|(faith, _)| faith)
    }

    pub(in crate::state) fn update_majority(&mut self) {
        self.majority = self.calculate_majority();
    }

    fn calculate_majority(&self) -> Option<(ReligionId, u16)> {
        let population = self.population;
        if population == 0 {
            return None;
        }
        // A larger pressure cannot receive fewer seats. With equal pressure
        // the later entry wins both apportionment and the final majority tie.
        let mut index = 0;
        let mut largest = 0;
        let mut sum = 0;
        for (i, row) in self.faiths.iter().enumerate() {
            sum += i64::from(row.pressure_q8);
            if row.pressure_q8 >= largest {
                largest = row.pressure_q8;
                index = i;
            }
        }
        if largest <= 0 {
            return None;
        }
        let religion = self.faiths[index].religion.into_option()?;
        let (followers, total) = allocation(&self.faiths, index, population, sum);
        (2 * followers >= total).then_some((religion, followers as u16))
    }
}

/// Rank one remainder without allocating a list of temporary follower records.
/// The Q8 divisor is truncated before the second division, as in XP2.
fn allocation(rows: &[CityFaith], index: usize, population: u16, total: i64) -> (i64, i64) {
    let pop = i64::from(population);
    if pop == 0 {
        return (0, 0);
    }
    let quota = total / pop;
    if quota == 0 {
        return (0, pop);
    }
    let pressure = i64::from(rows[index].pressure_q8);
    let remainder = pressure % quota;
    let whole = pressure / quota;
    let mut assigned = whole;
    let mut ahead = 0;
    // Only later rows beat this one on an equal remainder.
    for entry in &rows[..index] {
        let n = i64::from(entry.pressure_q8);
        assigned += n / quota;
        ahead += i64::from(n % quota > remainder);
    }
    for entry in &rows[index + 1..] {
        let n = i64::from(entry.pressure_q8);
        assigned += n / quota;
        ahead += i64::from(n % quota >= remainder);
    }
    let bonus = remainder > 0 && assigned + ahead < pop;
    (whole + i64::from(bonus), assigned.max(pop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remainder_rank_matches_distributing_one_citizen_at_a_time() {
        let values = [0, 1, 127, 128, 256, 50 * 256, 50 * 256 + 1, 200 * 256];
        for population in 1..=16 {
            for a in values {
                for b in values {
                    for c in values {
                        let pressures = [PER_CITIZEN, a, b, c];
                        let quota = pressures.iter().sum::<i32>() / i32::from(population);
                        let mut seats = pressures.map(|v| v / quota);
                        let mut rest = pressures.map(|v| v % quota);
                        for _ in seats.iter().sum::<i32>()..i32::from(population) {
                            let i = (0..4).max_by_key(|&i| rest[i]).unwrap();
                            assert!(rest[i] > 0);
                            seats[i] += 1;
                            rest[i] = 0;
                        }
                        let rows = pressures.map(|v| CityFaith::new(ReligionId::NONE, v));
                        for (i, n) in seats.into_iter().enumerate() {
                            assert_eq!(
                                allocation(
                                    &rows,
                                    i,
                                    population,
                                    i64::from(pressures.iter().sum::<i32>())
                                ),
                                (n.into(), population.into()),
                                "{pressures:?} at population {population}"
                            );
                        }
                    }
                }
            }
        }
    }
}
