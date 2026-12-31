//! Religion counts are valid only for the immutable snapshot borrowed by
//! a yield batch. A founder without an active bonus incurs no city scan.
use crate::state::GameState;
use c6_core::{PlayerId, ReligionId};
use c6_rules::{DistrictRole, ReligionMetric};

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
    pub(super) fn scale_percent(
        &mut self,
        s: &GameState,
        actor: PlayerId,
        metric: ReligionMetric,
    ) -> i32 {
        let Some(rel) = s.players().get(actor).and_then(|p| {
            crate::progression::religion::benefits::founder_faith(s, p).or_else(|| {
                if metric == ReligionMetric::ForeignCities {
                    crate::progression::culture::majority_religion(s, p)
                } else {
                    None
                }
            })
        }) else {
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
        // GetYieldFromBeliefs divides after multiplying the yield by the
        // worldwide count. Both stock per-follower beliefs pay in quarters,
        // exactly representable in hundredths as well as Q8.
        let count = match metric {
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
                return followers * 100 / i32::from(group.max(1));
            }
            ReligionMetric::WonderCities => *self.wonders.get_or_insert_with(|| {
                converted()
                    .filter(|c| c.territory.iter().any(|&p| s.board().wonder(p).is_some()))
                    .count() as i32
            }),
            ReligionMetric::District(role) => self
                .districts
                .get_or_insert_with(|| Self::districts(s, rel))[role as usize],
        };
        count * 100
    }

    fn districts(s: &GameState, rel: ReligionId) -> [i32; ROLES] {
        let r = s.rules();
        let mut result = [0; ROLES];
        for (_, city) in s.cities().iter() {
            if city.majority_religion() != Some(rel) {
                continue;
            }
            // Districts::GetNumDistrictsOfType requires completion and
            // accepts replacements. Pillage does not remove a district.
            for &id in &city.districts {
                if let Some(d) = s.districts().get(id)
                    && d.completed
                {
                    result[r.district(d.kind).role as usize] += 1;
                }
            }
        }
        result
    }
}
