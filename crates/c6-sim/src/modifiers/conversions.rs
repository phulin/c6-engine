//! Religion counts are valid only for the immutable snapshot borrowed by
//! a yield batch. A founder without an active bonus incurs no city scan.
use c6_core::{PlayerId, ReligionId};
use c6_rules::{CompiledRules, DistrictRole, ReligionMetric};
use c6_state::GameState;

const ROLES: usize = DistrictRole::Spaceport as usize + 1;
#[derive(Default)]
pub(super) struct ReligionCounts {
    owner: Option<PlayerId>,
    cities: Option<(i32, i32)>,
    followers: Option<i32>,
    wonders: Option<i32>,
    districts: Option<[i32; ROLES]>,
}

impl ReligionCounts {
    pub(super) fn count(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
        metric: ReligionMetric,
    ) -> i32 {
        let Some(rel) = s.players().get(actor).and_then(|p| p.religion) else {
            return 0;
        };
        if self.owner != Some(actor) {
            *self = Self {
                owner: Some(actor),
                ..Default::default()
            };
        }
        let converted = || {
            s.cities()
                .iter()
                .map(|(_, c)| c)
                .filter(|c| c.majority_religion() == Some(rel))
        };
        match metric {
            ReligionMetric::Cities | ReligionMetric::ForeignCities => {
                let (all, foreign) = *self.cities.get_or_insert_with(|| {
                    converted().fold((0, 0), |(n, f), c| (n + 1, f + i32::from(c.owner != actor)))
                });
                if metric == ReligionMetric::Cities {
                    all
                } else {
                    foreign
                }
            }
            ReligionMetric::FollowersPer(group) => {
                let followers = *self.followers.get_or_insert_with(|| {
                    s.cities()
                        .iter()
                        .map(|(_, c)| i32::from(c.followers(rel)))
                        .sum()
                });
                followers / i32::from(group.max(1))
            }
            ReligionMetric::WonderCities => *self.wonders.get_or_insert_with(|| {
                converted()
                    .filter(|c| c.territory.iter().any(|&p| s.board().wonder(p).is_some()))
                    .count() as i32
            }),
            ReligionMetric::District(role) => self
                .districts
                .get_or_insert_with(|| Self::districts(r, s, rel))[role as usize],
        }
    }

    fn districts(r: &CompiledRules, s: &GameState, rel: ReligionId) -> [i32; ROLES] {
        let mut result = [0; ROLES];
        for (_, city) in s.cities().iter() {
            if city.majority_religion() != Some(rel) {
                continue;
            }
            // Count each role once per converted city, including replacements.
            let mut present = 0u32;
            for &id in &city.districts {
                if let Some(d) = s.districts().get(id)
                    && d.completed
                    && !d.pillaged
                {
                    let role = r.district(d.kind).role as usize;
                    let bit = 1u32 << role;
                    if present & bit == 0 {
                        result[role] += 1;
                        present |= bit;
                    }
                }
            }
        }
        result
    }
}
