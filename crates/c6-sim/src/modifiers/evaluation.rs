//! Most entries of a bucket belong to policies, buildings or promotions
//! that the subject doesn't have. Rule those out by type before evaluating.
use super::*;
use c6_rules::Sources;

#[derive(Clone, Copy)]
pub struct Evaluation<'a, 'r> {
    pub(crate) rules: &'r CompiledRules,
    pub(crate) state: &'a GameState,
    pub player: Option<&'a crate::state::Player>,
    pub city: Option<&'a crate::state::City>,
    pub unit: Option<&'a crate::state::Unit>,
    pub plot: Option<PlotId>,
    pub foreign_player: Option<&'a crate::state::Player>,
    pub combat: Option<CombatEvalFacts<'r>>,
    pub great_person: Option<c6_rules::GreatPersonClass>,
    pub work: Option<c6_rules::WorkKind>,
    pub adjacency: i32,
    /// Forecasts can replace the current queue item.
    pub production: Option<crate::state::ProductionItem>,
    pub target: Option<c6_core::UnitKind>,
    pub delayed_formation: Option<c6_rules::MilitaryFormation>,
    pub observer: Option<PlayerId>,
    pub prior_city_state_bonus: Option<(c6_rules::CityState, bool)>,
    pub friendly: Option<bool>,
    pub(crate) movement: Option<MovementSite>,
    pub(crate) ground: Option<(bool, bool)>,
}
impl<'a, 'r> Evaluation<'a, 'r> {
    pub fn for_player(rules: &'r CompiledRules, state: &'a GameState, id: PlayerId) -> Self {
        Self {
            rules,
            state,
            player: state.players().get(id),
            city: None,
            unit: None,
            plot: None,
            foreign_player: None,
            combat: None,
            great_person: None,
            work: None,
            adjacency: 0,
            production: None,
            target: None,
            delayed_formation: None,
            observer: None,
            prior_city_state_bonus: None,
            friendly: None,
            movement: None,
            ground: None,
        }
    }
    pub fn for_city(
        rules: &'r CompiledRules,
        state: &'a GameState,
        id: PlayerId,
        city: CityId,
    ) -> Self {
        Self {
            city: state.cities().get(city),
            ..Self::for_player(rules, state, id)
        }
    }
    pub fn for_unit(
        rules: &'r CompiledRules,
        state: &'a GameState,
        id: PlayerId,
        unit: UnitId,
        plot: PlotId,
    ) -> Self {
        Self {
            unit: state.units().get(unit),
            plot: Some(plot),
            ..Self::for_player(rules, state, id)
        }
    }
    pub(crate) fn for_trade(
        rules: &'r CompiledRules,
        state: &'a GameState,
        origin: &'a crate::state::City,
        partner: PlayerId,
    ) -> Self {
        Self {
            city: Some(origin),
            foreign_player: state.players().get(partner),
            friendly: Some(origin.owner == partner),
            ..Self::for_player(rules, state, origin.owner)
        }
    }
    pub fn owner(&self) -> PlayerId {
        self.player.map_or(PlayerId::NONE, |p| p.id)
    }
    #[inline]
    pub(super) fn tech_completions(self, tech: c6_core::TechKind) -> i32 {
        self.player
            .filter(|p| p.has_tech(tech))
            .map_or(0, |p| 1 + p.repeated_techs as i32)
    }
    #[inline]
    pub(super) fn source(self, m: &CompiledModifier, plot_city: Option<CityId>) -> bool {
        let state = self.state;
        let source = m.source;
        let target = m.def.target;
        let Some(player) = self.player else {
            return false;
        };
        let source = match (source, target) {
            (ModifierSource::Building(kind), TargetKind::Player) => {
                ModifierSource::EmpireBuilding(kind)
            }
            _ => source,
        };
        match source {
            // Compiled trait slices are selected by the actor's leader before evaluation.
            ModifierSource::Global
            | ModifierSource::Leader(_)
            | ModifierSource::Civilization(_) => true,
            ModifierSource::Belief(id, kind) => {
                use c6_rules::BeliefKind::*;
                let founded = || player.religion.and_then(|rid| state.religions().get(rid));
                let local = || {
                    self.city
                        .and_then(|c| c.majority_religion())
                        .and_then(|rid| state.religions().get(rid))
                };
                match kind {
                    Pantheon => player.pantheon == Some(id),
                    Founder => founded().is_some_and(|r| r.founder_belief == id),
                    // Warrior Monks grants its player trigger to the founder.
                    Follower if target == TargetKind::Player => {
                        founded().is_some_and(|r| r.follower_belief == id)
                    }
                    Follower => local().is_some_and(|r| r.follower_belief == id),
                    Worship => local().is_some_and(|r| r.worship == Some(id)),
                    // Missionary Zeal attaches to the founder's units, including
                    // those bought in cities following somebody else's religion.
                    Enhancer if self.combat.is_some() || self.city.map(|c| c.id).is_none() => {
                        founded().is_some_and(|r| r.enhancer == Some(id))
                    }
                    Enhancer => local().is_some_and(|r| r.enhancer == Some(id)),
                }
            }
            ModifierSource::Policy(kind) => player.has_policy_effects(kind),
            ModifierSource::Government(kind) => player.government == kind,
            ModifierSource::Building(kind) if target == TargetKind::Plot => plot_city
                .and_then(|id| state.cities().get(id))
                .is_some_and(|c| c.owner == self.owner() && c.has_operating_building(kind)),
            ModifierSource::EmpireBuilding(kind) => player.cities.iter().any(|&id| {
                state
                    .cities()
                    .get(id)
                    .is_some_and(|c| c.has_operating_building(kind))
            }),
            ModifierSource::Building(kind) => {
                self.city.is_some_and(|c| c.has_operating_building(kind))
            }
            ModifierSource::District(kind) => self.city.is_some_and(|c| {
                c.districts.iter().any(|&did| {
                    state
                        .districts()
                        .get(did)
                        .is_some_and(|d| d.kind == kind && d.completed && !d.pillaged)
                })
            }),
            ModifierSource::Wonder(kind) => state
                .operating_wonder_city(kind)
                .and_then(|cid| state.cities().get(cid))
                .is_some_and(|c| c.owner == self.owner()),
            ModifierSource::Promotion(kind) => self.unit.is_some_and(|u| u.has_promotion(kind)),
            ModifierSource::Unit(kind) => self.unit.is_some_and(|u| u.kind == kind),
        }
    }

    #[inline]
    pub(crate) fn active(self, m: &CompiledModifier) -> bool {
        let plot_city = if m.def.target == TargetKind::Plot {
            self.plot.and_then(|p| self.state.board().city_owner(p))
        } else {
            None
        };
        if !self.source(m, plot_city) {
            return false;
        }
        if m.def.channel == Channel::CityPower
            && m.def.predicate
                == Predicate::EstablishedPromotion(c6_rules::GovernorPromotion::RenewableEnergy)
            && let ModifierSource::Building(k) = m.source
            && self.city.is_some_and(|c| {
                c.pending_renewables
                    .contains(&crate::state::governors::RenewableSource::Building(k))
            })
        {
            return false;
        }
        if matches!(m.def.channel, Channel::Amenities | Channel::GrowthPercent)
            && let Some(city) = self.city.map(|c| c.id)
            && let Some((_, minor)) = district_bonus(m)
            && self
                .player
                .is_some_and(|p| p.retained_district_bonuses().contains(&(city, minor)))
        {
            return self.matches(&Predicate::ReceivesCityStateBonus(minor));
        }
        if let Predicate::SpecialtyDistricts(n) = m.def.predicate
            && let Some(city) = self.city.map(|c| c.id)
            && self
                .player
                .is_some_and(|p| p.retained_specialty_requirement(city, m.source, n))
        {
            return true;
        }
        if m.def.channel == Channel::BuildingYieldPercent
            && let ModifierSource::Policy(card) = m.source
            && let Some(city) = self.city.map(|c| c.id)
            && let Some(adjacency) = self.player.and_then(|p| p.policy_adjacency(city, card))
        {
            return Self { adjacency, ..self }.matches(&m.def.predicate);
        }
        self.matches(&m.def.predicate)
    }

    /// Whether the subject could have any source in this run.
    #[inline]
    fn any(&self, target: TargetKind, sources: &Sources) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        match sources {
            Sources::Any => true,
            Sources::Belief => {
                player.pantheon.is_some()
                    || player.religion.is_some()
                    || self.city.is_some_and(|c| c.majority_religion().is_some())
            }
            Sources::Policy(mask) => player
                .active_policies
                .iter()
                .any(|k| mask.contains(k.index())),
            Sources::Government(mask) => mask.contains(player.government.index()),
            // These find the building in another city.
            Sources::Building(_) if matches!(target, TargetKind::Player | TargetKind::Plot) => true,
            Sources::Building(mask) => self
                .city
                .is_some_and(|c| mask.intersects(&c.buildings.into())),
            Sources::District(mask) => self.city.is_some_and(|c| {
                c.districts
                    .iter()
                    .filter_map(|&id| self.state.districts().get(id))
                    .any(|d| mask.contains(d.kind.index()))
            }),
            Sources::Promotion(mask) => self.unit.is_some_and(|u| mask.intersects(&u.promotions)),
            Sources::Unit(mask) => self.unit.is_some_and(|u| mask.contains(u.kind.index())),
        }
    }

    /// The entries worth evaluating, in catalog order.
    #[inline]
    pub(crate) fn entries(
        self,
        target: TargetKind,
        channel: Channel,
    ) -> impl Iterator<Item = &'r CompiledModifier> + use<'a, 'r> {
        let rules = self.rules;
        rules
            .modifiers
            .runs(target, channel)
            .iter()
            .filter(move |run| self.any(target, &run.sources))
            .flat_map(|run| rules.modifiers.run(run))
            .chain(
                rules
                    .modifiers
                    .traits(self.player.and_then(|p| p.leader), target, channel),
            )
    }
    #[inline]
    pub(crate) fn matching(
        self,
        target: TargetKind,
        channel: Channel,
    ) -> impl Iterator<Item = &'r CompiledModifier> + use<'a, 'r> {
        self.entries(target, channel)
            .filter(move |m| self.active(m))
    }
}

/// The stock Muscat and Mitla grants each attach one CityHasDistrict
/// requirement to the cities of every recipient.
pub(crate) fn district_bonus(
    m: &CompiledModifier,
) -> Option<(c6_core::DistrictKind, c6_rules::CityState)> {
    if m.source != ModifierSource::Global {
        return None;
    }
    let Predicate::All(parts) = &m.def.predicate else {
        return None;
    };
    match parts.as_slice() {
        [
            Predicate::HasDistrict(k),
            Predicate::ReceivesCityStateBonus(minor),
        ] => Some((*k, *minor)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipping_absent_sources_keeps_every_active_entry_in_order() {
        let rules = c6_rules::stock_rules();
        let mut state = crate::Simulator::new_stock(Default::default()).snapshot();
        let owner = PlayerId::new(0);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let (settler, uid) = {
            let units = &w.state().players().get(owner).unwrap().units;
            (units[0], units[1])
        };
        let plot = w.state().units().get(settler).unwrap().plot;
        let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, plot, "City".into());
        let all = &rules.rules;
        let shared = all.global_modifiers.iter();
        let mut hooks = Vec::new();
        for m in shared
            .chain(all.beliefs.iter().flat_map(|d| &d.modifiers))
            .chain(all.policies.iter().flat_map(|d| &d.modifiers))
            .chain(all.governments.iter().flat_map(|d| &d.modifiers))
            .chain(all.buildings.iter().flat_map(|d| &d.modifiers))
            .chain(all.buildings.iter().flat_map(|d| &d.empire_modifiers))
            .chain(all.districts.iter().flat_map(|d| &d.modifiers))
            .chain(all.wonders.iter().flat_map(|d| &d.modifiers))
            .chain(all.promotions.iter().flat_map(|d| &d.modifiers))
            .chain(all.units.iter().flat_map(|d| &d.modifiers))
        {
            if !hooks.contains(&(m.target, m.channel)) {
                hooks.push((m.target, m.channel));
            }
        }
        let mut matched = 0;
        for step in 0..60 {
            fn nth<T>(list: &[T], i: usize) -> &T {
                &list[i % list.len()]
            }
            w.edit_city(city, |c| {
                c.buildings.insert(nth(&all.buildings, step).kind.index());
                if step % 3 == 0 {
                    let k = nth(&all.buildings, step / 2).kind;
                    c.pillaged_buildings.insert(k.index());
                }
            });
            w.edit_unit(uid, |u| {
                u.kind = nth(&all.units, step).kind;
                u.promotions = Default::default();
                u.promotions
                    .insert(nth(&all.promotions, step * 2).kind.index());
            });
            let p = w.player_mut(owner).unwrap();
            *p.active_policies_mut() = vec![
                nth(&all.policies, step).kind,
                nth(&all.policies, step * 3).kind,
            ];
            p.set_government(nth(&all.governments, step).kind);
            w.claim_pantheon(owner, nth(&all.beliefs, step).id);
            let s = w.state();
            for ctx in [
                Evaluation::for_player(rules, s, owner),
                Evaluation::for_city(rules, s, owner, city),
                Evaluation::for_unit(rules, s, owner, uid, plot),
            ] {
                for &(target, channel) in &hooks {
                    let actual: Vec<_> = ctx
                        .matching(target, channel)
                        .map(std::ptr::from_ref)
                        .collect();
                    let leader = s.players().get(owner).unwrap().leader;
                    let expected: Vec<_> = rules
                        .modifiers
                        .slice(target, channel)
                        .iter()
                        .chain(rules.modifiers.traits(leader, target, channel))
                        .filter(|m| ctx.active(m))
                        .map(std::ptr::from_ref)
                        .collect();
                    assert_eq!(actual, expected, "step {step}, {target:?} {channel:?}");
                    matched += actual.len();
                }
            }
        }
        assert!(matched > 1000, "{matched}");
    }
}
