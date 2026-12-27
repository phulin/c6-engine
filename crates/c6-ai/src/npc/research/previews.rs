//! Policy analyses follow the civic pass. A civic can only read the values
//! completed during the last pass. Compute government values before changing
//! the best policy in each slot so their slot contribution has the same delay.
use crate::npc::value;
use c6_core::{CivicKind, GovernmentKind, PolicyKind};
use c6_rules::{Age, GovernmentDef, PolicyDef, PolicyRestriction, PolicySlotKind};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

const ONE: i32 = 256;
const INVALID: i32 = -9999 * ONE;
const UNRATED: i32 = -ONE;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Previews {
    governments: Vec<i32>,
    policies: Vec<i32>,
    best: [i32; 4],
}

fn slot_value(g: &GovernmentDef, best: [i32; 4]) -> i32 {
    let counts = [
        g.military_slots,
        g.economic_slots,
        g.diplomatic_slots,
        g.wildcard_slots,
    ];
    counts
        .into_iter()
        .zip(best)
        .enumerate()
        .map(|(slot, (count, rating))| {
            let single = rating / 10;
            (0..i32::from(count))
                .map(|index| {
                    // Wildcard weights are 1, 1, 1/2, 1/3, 1/3...
                    let divisor = if slot == PolicySlotKind::Wildcard as usize {
                        index.clamp(1, 3)
                    } else {
                        index + 1
                    };
                    single / divisor
                })
                .sum::<i32>()
        })
        .sum()
}

fn cached_uplift(current: i32, candidate: i32) -> i32 {
    (candidate - current).max(candidate >> 1)
}

impl Previews {
    fn government(&self, g: GovernmentKind) -> i32 {
        self.governments.get(g.index()).copied().unwrap_or(0)
    }
    fn policy(&self, k: PolicyKind) -> i32 {
        self.policies.get(k.index()).copied().unwrap_or(UNRATED)
    }
    pub(super) fn governments(&self, v: &PlayerView<'_>, c: CivicKind) -> i32 {
        let current = self.government(v.player().government);
        v.rules()
            .governments
            .iter()
            .filter(|g| g.prereq_civic == Some(c))
            .map(|g| cached_uplift(current, self.government(g.kind)))
            .sum()
    }
    pub(super) fn policies(&self, v: &PlayerView<'_>, c: CivicKind) -> i32 {
        let weakest = v
            .player()
            .active_policies
            .iter()
            .map(|&k| self.policy(k))
            .min()
            .unwrap_or(0)
            .max(0);
        let best = v
            .rules()
            .policies
            .iter()
            .filter(|p| p.prereq_civic == Some(c))
            .map(|p| self.policy(p.kind))
            .max()
            .unwrap_or(0);
        (best - weakest).max(20 * ONE)
    }
    pub(super) fn refresh(
        &mut self,
        v: &PlayerView<'_>,
        civic_value: impl Fn(CivicKind) -> i32,
        government_effect: impl Fn(&GovernmentDef, i32) -> i32,
        policy_effect: impl Fn(&PolicyDef, i32) -> i32,
    ) {
        let speed = v.game_speed();
        let short = speed.adjust(50);
        let standard = speed.adjust(100);
        let discount = speed.inverse_q8(2 * ONE);
        let r = v.rules();
        let player = v.player();
        self.governments.resize(r.governments.len(), 0);
        for g in &r.governments {
            let income = g.favor * 179;
            self.governments[g.kind.index()] =
                slot_value(g, self.best) + value::income(income, discount, standard) - income
                    + government_effect(g, standard);
        }
        self.policies.resize(r.policies.len(), UNRATED);
        self.best = [i32::MIN; 4];
        for p in &r.policies {
            if p.restriction == PolicyRestriction::Removed {
                continue;
            }
            let rated = match p.restriction {
                PolicyRestriction::DarkAge(from, until) => {
                    player.ages.age == Age::Dark && (from..=until).contains(&v.world_era())
                }
                _ => p
                    .prereq_civic
                    .is_some_and(|c| player.has_civic(c) || civic_value(c) > 0),
            };
            // Both minor civilization levels are ineligible for every
            // Great Person class, regardless of offers to major players.
            let score = if !rated {
                UNRATED
            } else if p.requires_available_person.is_some()
                || [p.obsolete_civic, p.alternate_obsolete_civic]
                    .into_iter()
                    .flatten()
                    .any(|c| player.has_civic(c))
            {
                INVALID
            } else {
                let age = if matches!(p.restriction, PolicyRestriction::DarkAge(..)) {
                    250 * ONE
                } else {
                    0
                };
                age + policy_effect(p, short)
            };
            self.policies[p.kind.index()] = score;
            for slot in [p.slot, PolicySlotKind::Wildcard] {
                if let Some(best) = self.best.get_mut(slot as usize) {
                    *best = (*best).max(score);
                }
            }
        }
        let wild = self.best[PolicySlotKind::Wildcard as usize];
        for score in &mut self.best {
            if *score == i32::MIN {
                *score = wild.max(0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{effects::Effects, preferences::Preferences};
    use super::*;
    use c6_core::{PlayerId, PlotId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::{SimRuntime, lifecycle, visibility};
    use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind};

    fn fixture(island: bool, test: impl FnOnce(&PlayerView<'_>)) {
        let (r, ids) = stock_rules();
        let mut s = GameState::new(
            7,
            7,
            200,
            Board::new(12, 12, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let me = w.add_player(Player::new(
            PlayerId::NONE,
            "Minor".into(),
            PlayerKind::CityState,
            144,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        let center = PlotId::new(78);
        if island {
            for p in w.state().board().geometry().neighbors_raw(center) {
                w.set_terrain(p, Terrain::Coast, false);
            }
        }
        lifecycle::apply_found_city(r, ids, &mut w, me, UnitId::NONE, center, "Minor".into());
        let mut runtime = SimRuntime::rebuild(w.state());
        visibility::refresh_all(r, &mut w, &mut runtime);
        let view = PlayerView::new(r, ids, &s, &runtime, me).unwrap();
        test(&view);
    }
    #[test]
    fn naval_preferences_take_effect_on_the_following_activation_only() {
        fixture(false, |v| assert_eq!(v.settled_island_status(), None));
        fixture(true, |v| {
            assert_eq!(v.settled_island_status(), Some(true));
            let mut prefs = Preferences::default();
            let ids = v.stock_ids();
            prefs.activate(v);
            assert!(!prefs.favors(v, ids.sailing));
            let mut cold: Preferences =
                bincode::deserialize(&bincode::serialize(&prefs).unwrap()).unwrap();
            cold.activate(v);
            let mut preferred = v
                .rules()
                .techs
                .iter()
                .filter(|t| cold.favors(v, t.kind))
                .map(|t| t.kind)
                .collect::<Vec<_>>();
            preferred.sort();
            let mut expected = [
                ids.sailing,
                ids.celestial_navigation,
                ids.shipbuilding,
                ids.cartography,
            ];
            expected.sort();
            assert_eq!(preferred, expected);
        });
    }
    #[test]
    fn policy_preview_read_before_refresh_and_government_uses_previous_slot_maximum() {
        fixture(false, |v| {
            let contracts = crate::npc::Contracts::default();
            let effects = Effects::new(v, &[], &contracts, &v.research_and_production().1);
            let ids = v.stock_ids();
            let r = v.rules();
            let mut cache = Previews::default();
            let law = ids.c_code_of_laws;
            let early = r.government(ids.autocracy).prereq_civic.unwrap();
            assert_eq!(cache.policies(v, law), 20 * ONE);
            assert_eq!(cache.governments(v, early), 0);
            let run = |cache: &mut Previews| {
                cache.refresh(
                    v,
                    |c| i32::from(c == law),
                    |g, h| {
                        assert_eq!(h, 100);
                        effects.government(g, h)
                    },
                    |p, h| {
                        assert_eq!(h, 50);
                        effects.policy(&p.modifiers, h)
                    },
                )
            };
            run(&mut cache);
            assert!(cache.governments(v, early) > 0);
            assert_eq!(cache.policy(ids.agoge), UNRATED);
            assert_eq!(
                cache.policy(ids.urban_planning),
                (value::income(ONE, 512, 50) - ONE) & !255
            );
            assert!(cache.policies(v, law) > 20 * ONE);
            assert_eq!(cache.government(ids.chiefdom), 0);
            let mut saved: Previews =
                bincode::deserialize(&bincode::serialize(&cache).unwrap()).unwrap();
            let expected = slot_value(r.government(ids.chiefdom), cache.best);
            run(&mut saved);
            assert!(expected > 0);
            assert_eq!(saved.government(ids.chiefdom), expected);
            run(&mut cache);
            assert_eq!(saved, cache);
        })
    }
    #[test]
    fn wildcard_slot_weight_plateaus_and_government_uplift_has_floor() {
        let (r, ids) = stock_rules();
        let mut g = r.government(ids.chiefdom).clone();
        g.wildcard_slots = 5;
        g.economic_slots = 3;
        assert_eq!(
            slot_value(&g, [0, 600, 0, 600]),
            (60 + 30 + 20) + (60 + 60 + 30 + 20 + 20)
        );
        assert_eq!(cached_uplift(400, 200), 100);
        assert_eq!(cached_uplift(40, 200), 160);
    }
}
