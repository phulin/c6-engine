//! XP2 ValueManager contributions for a single research goal. Values
//! are Q8. The benefits of earlier unlocks are aggregated separately.
use super::*;
use crate::npc::{
    Sighting,
    production::{Evaluation, Military},
    tactics::workers,
    value,
};
use c6_core::TechKind;
use c6_rules::{UnitDef, WeaponProject};

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Tech(TechKind),
    Civic(CivicKind),
}
const ONE: i32 = 256;
pub(super) struct Scores<'a> {
    horizon: i32,
    discount: i32,
    cities: Vec<Evaluation<'a>>,
    pub(super) deposits: Vec<c6_core::ResourceKind>,
    desired: Option<TechKind>,
    wars: i32,
    pub(super) combat: i32,
}

impl<'a> Scores<'a> {
    pub fn new(
        v: &'a PlayerView<'a>,
        memory: &[Sighting],
        research: Research<'a>,
        outputs: &'a [c6_view::ProductionForecast<'a>],
        prior_techs: c6_core::BitMask128,
        best_trade: i32,
        naval: bool,
    ) -> Self {
        let mut military = v
            .owned_cities()
            .next()
            .map(|(_, city)| Military::assess(v, city, memory, prior_techs))
            .unwrap_or_default();
        military.naval = naval;
        let desired = if military.major_war {
            v.rules()
                .units
                .iter()
                .filter(|d| {
                    d.domain != c6_rules::Domain::Sea && !v.player().has_unit_prerequisites(d)
                })
                .filter_map(|d| {
                    let tech = d.prereq_tech?;
                    let (eff, all, _) = military.efficiencies(v, d);
                    (eff > 0 && v.iter_available_techs().any(|k| k == tech)).then_some((
                        eff,
                        all,
                        d.melee.max(d.ranged),
                        std::cmp::Reverse(d.collection_index),
                        tech,
                    ))
                })
                .max()
                .map(|x| x.4)
        } else {
            None
        };
        Self {
            deposits: Vec::new(),
            desired,
            wars: military.major_wars,
            combat: military.combat_preference(),
            horizon: v.game_speed().adjust(100),
            discount: v.game_speed().inverse_q8(2 * ONE),
            cities: outputs
                .iter()
                .map(|&forecast| {
                    let mut military = Military::assess(v, forecast.city(), memory, prior_techs);
                    military.naval = naval;
                    Evaluation::new(v, forecast, outputs, research, military, best_trade)
                })
                .collect(),
        }
    }
    pub(super) fn defenders(
        &mut self,
        v: &PlayerView<'_>,
        army: &crate::npc::homeland::StandingArmy,
    ) {
        for city in &mut self.cities {
            city.military.assigned(v, army);
        }
        if let Some(city) = self.cities.first() {
            self.combat = city.military.combat_preference();
        }
    }
    fn stream(&self, amount: i32, start: i32) -> i32 {
        if start == self.horizon {
            return value::fixed(amount, self.discount, start);
        }
        value::income(amount, self.discount, self.horizon)
            - value::income(amount, self.discount, start)
    }
    fn military(&self, v: &PlayerView<'_>, d: &UnitDef, tech: bool) -> i32 {
        if !v.trainable_unit_type(d.kind) {
            return 0;
        }
        let mut total = 0;
        let mut count = 0;
        for city in &self.cities {
            if let Some(bid) = city.potential_unit(d.kind)
                && bid > 0
            {
                total += if tech { bid.min(50 * ONE) } else { bid };
                count += 1;
            }
        }
        let average = total / count.max(1);
        let mut score = average * if tech { 10 } else { 1 };
        for (_, u) in v
            .owned_units()
            .filter(|(_, u)| v.rules().unit(u.kind).upgrade_to == Some(d.kind))
        {
            let price = v.base_upgrade_price(u.kind).unwrap();
            score += (average - value::gold(v, (price * 256 / 100) as i32)).max(20 * ONE);
        }
        score
    }

    fn projects(&self, v: &PlayerView<'_>, tech: TechKind, turns: i32) -> i32 {
        let mut sum = 0;
        for &k in &v.rules().unlocks.tech(tech).projects {
            let project = v.rules().project(k);
            if k == c6_core::ProjectKind::EarthSatellite {
                for n in [
                    v.plot_count() - v.player().discovered.iter_ones().count(),
                    (v.plot_count() - v.player().visible.iter_ones().count()) / 2,
                ] {
                    sum += value::fixed(n as i32 * ONE, self.discount, turns);
                }
            }
            let amount = if project.space.is_some() {
                let mut depth = 1;
                let mut parent = project.prerequisite;
                while let Some(id) = parent {
                    depth += 1;
                    parent = v.rules().project(id).prerequisite;
                }
                // Space race weight 100, then the Q8 representation of 0.1.
                100 * depth * depth * 25
            } else {
                ONE
            };
            sum += self.stream(amount, turns);
            if matches!(project.weapon, Some(WeaponProject::Produce(..))) {
                sum += self.stream(25 * (ONE + 128 * self.wars), turns)
            }
        }
        sum
    }
    fn resources(&self, v: &PlayerView<'_>, tech: TechKind, turns: i32) -> i32 {
        let mut score = 0;
        for &k in &v.rules().unlocks.tech(tech).resources {
            if self.deposits.contains(&k) {
                score += workers::resource(v, k, turns, 1, self.cities.iter().map(|e| e.forecast))
            }
        }
        score
    }
    pub fn solo(
        &self,
        v: &PlayerView<'_>,
        goal: Goal,
        turns: i32,
        previews: &Previews,
        preferences: &Preferences,
    ) -> i32 {
        let tech = matches!(goal, Goal::Tech(_));
        if turns > self.horizon || !tech && turns == self.horizon {
            return -9999 * ONE;
        }
        let r = v.rules();
        let era = v.world_era() as i32;
        let mut score = match goal {
            Goal::Tech(t) => {
                let d = r.tech(t);
                let mut base = 5;
                if t == TechKind::Sailing || t == TechKind::CelestialNavigation {
                    base += 1
                }
                if d.allows_embark {
                    // ValueManager rewards favored EmbarkAll independently
                    // of the later multiplier on the full prerequisite chain.
                    base += if preferences.favors(t) { 10 } else { 5 }
                }
                base *= 1 + (era - d.era as i32).max(0);
                self.stream(base * ONE, turns)
                    + self.projects(v, t, turns)
                    + self.resources(v, t, turns)
                    + if v.player().kind == c6_sim::state::PlayerKind::CityState {
                        0
                    } else {
                        self.stream(v.research_tourism(t) * ONE, turns)
                    }
            }
            Goal::Civic(c) => {
                let d = r.civic(c);
                let mut base = self.stream(5 * ONE, turns);
                base += previews.governments(v, c);
                base *= (era - d.era as i32).max(1);
                if d.unlocks_formation.is_some() {
                    base += 100 * self.combat
                }
                // GrantCombatAdjacency values the cached all-domain force
                // over the remaining horizon. Modifier analysts return whole points.
                if d.unlocks_flanking {
                    base += self.stream(v.player().military_strength_without_gold * ONE, turns)
                        / ONE
                        * ONE;
                }
                // GrantInfluenceTokenEffect uses the player's live threshold.
                // It starts at zero until a government supplies one.
                if d.envoy_grant != 0
                    && let Some(government) = r.governments.get(v.player().government.index())
                {
                    let threshold = v
                        .game_speed()
                        .adjust(i32::from(government.influence_threshold));
                    let tokens = threshold * i32::from(d.envoy_grant) * (ONE / 2);
                    base += value::fixed(tokens, self.discount, turns) / ONE * ONE;
                }
                // The policy contribution has a floor even for an empty list.
                base + previews.policies(v, c)
            }
        };
        let unlocks = match goal {
            Goal::Tech(t) => r.unlocks.tech(t),
            Goal::Civic(c) => r.unlocks.civic(c),
        };
        for &kind in &unlocks.units {
            score += self.military(v, r.unit(kind), tech)
        }
        for &kind in &unlocks.buildings {
            let d = r.building(kind);
            if !d.unique && !d.worship {
                score += self.stream(128, turns)
            }
        }
        for _ in &unlocks.wonders {
            score += self.stream(ONE, turns)
        }
        for &kind in &unlocks.districts {
            if !r.district(kind).unique {
                score += self.stream((3 + v.player().era as i32) * ONE, turns)
            }
        }
        if matches!(goal,Goal::Tech(t) if Some(t)==self.desired) {
            score = score * 3 >> 1;
        }
        // GameEffectAnalysis runs after the desired-tech bonus and adds
        // whole points per subject, even for a fractional income stream.
        let whole = c6_core::Q8::floor_whole;
        score += match goal {
            Goal::Civic(c) if r.civic(c).favor > 0 => {
                whole(self.stream(r.civic(c).favor as i32 * 179, turns))
            }
            Goal::Tech(TechKind::Printing | TechKind::Computers)
            | Goal::Civic(CivicKind::Environmentalism)
                if v.player().kind == c6_sim::state::PlayerKind::CityState =>
            {
                0
            }
            Goal::Tech(TechKind::Mathematics) => v
                .units_in_slot_order()
                .take(51)
                .filter(|(_, u)| r.unit(u.kind).domain == c6_rules::Domain::Sea)
                .filter_map(|(id, _)| {
                    let moves = v.movement_allowance(id)?.q8() / 256;
                    if moves == 0 {
                        return None;
                    }
                    let bonus =
                        (v.current_unit_cost(id)? as f32 * 0.5 / moves as f32 * ONE as f32) as i32;
                    Some(whole(value::fixed(bonus, self.discount, turns)))
                })
                .sum(),
            Goal::Tech(TechKind::Printing) => v
                .cities_in_slot_order()
                .take(51)
                .map(|(id, c)| {
                    let writing = c
                        .works
                        .iter()
                        .filter(|w| w.kind == c6_rules::WorkKind::Writing)
                        .count() as i32;
                    if writing == 0 {
                        return 0;
                    }
                    let average = v.work_tourism(id).unwrap_or_default() / writing;
                    whole(self.stream(2 * ONE * average, turns))
                })
                .sum(),
            Goal::Tech(TechKind::Computers) | Goal::Civic(CivicKind::Environmentalism) => {
                let tourism: i32 = v
                    .owned_cities()
                    .filter_map(|(id, _)| v.city_tourism(id))
                    .sum();
                whole(self.stream(tourism * (ONE / 4), turns))
            }
            Goal::Civic(CivicKind::ForeignTrade) => self
                .cities
                .first()
                .map_or(0, |c| whole(c.trade_route(1, turns, self.horizon))),
            _ => 0,
        };
        if matches!(
            goal,
            Goal::Tech(TechKind::Computers)
                | Goal::Civic(
                    CivicKind::DiplomaticService
                        | CivicKind::Nationalism
                        | CivicKind::Ideology
                        | CivicKind::ColdWar
                )
        ) {
            score += whole(self.stream(20 * ONE, turns));
        }
        score
    }
}
