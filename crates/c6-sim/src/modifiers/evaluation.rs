use super::*;
#[derive(Clone, Copy)]
pub struct Evaluation<'a> {
    pub(super) state: &'a GameState,
    pub(super) player: Option<&'a crate::state::Player>,
    pub(super) city: Option<&'a crate::state::City>,
    pub(super) unit: Option<&'a crate::state::Unit>,
    pub plot: Option<PlotId>,
    pub(super) foreign_player: Option<&'a crate::state::Player>,
    pub combat: Option<CombatEvalFacts<'a>>,
    pub great_person: Option<c6_rules::GreatPersonClass>,
    pub work: Option<c6_rules::WorkKind>,
    pub adjacency: i32,
    /// Forecasts can replace the current queue item.
    pub(super) production: Option<crate::state::ProductionItem>,
    pub target: Option<c6_core::UnitKind>,
    pub(super) observer: Option<&'a crate::state::Player>,
    pub friendly: Option<bool>,
    pub(crate) movement: Option<MovementSite>,
    pub(crate) ground: Option<(bool, bool)>,
}
impl<'a> Evaluation<'a> {
    pub fn for_player(state: &'a GameState, id: PlayerId) -> Self {
        Self {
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
            observer: None,
            friendly: None,
            movement: None,
            ground: None,
        }
    }
    pub fn for_city(state: &'a GameState, id: CityId) -> Self {
        let city = state.cities().get(id);
        Self {
            city,
            ..Self::for_player(state, city.map_or(PlayerId::NONE, |c| c.owner))
        }
    }

    /// A governor or visiting worker can act in a city owned by someone else.
    pub fn for_city_as(state: &'a GameState, actor: PlayerId, id: CityId) -> Self {
        Self {
            city: state.cities().get(id),
            ..Self::for_player(state, actor)
        }
    }

    pub fn for_unit(state: &'a GameState, id: c6_core::UnitId) -> Self {
        let Some(unit) = state.units().get(id) else {
            return Self::for_player(state, PlayerId::NONE);
        };
        Self::for_projected_unit(state, unit, unit.plot)
    }

    pub(crate) fn for_projected_unit(
        state: &'a GameState,
        unit: &'a crate::state::Unit,
        plot: PlotId,
    ) -> Self {
        Self {
            unit: Some(unit),
            plot: Some(plot),
            ..Self::for_player(state, unit.owner)
        }
    }

    pub(crate) fn with_unit(mut self, id: c6_core::UnitId) -> Self {
        self.unit = self.state.units().get(id);
        self
    }

    pub(crate) fn against(mut self, other: Option<PlayerId>) -> Self {
        self.foreign_player = other.and_then(|id| self.state.players().get(id));
        self
    }

    pub(crate) fn observed_by(mut self, observer: Option<PlayerId>) -> Self {
        self.observer = observer.and_then(|id| self.state.players().get(id));
        self
    }

    pub fn producing(mut self, item: crate::state::ProductionItem) -> Self {
        self.production = Some(item);
        self.target = item.unit();
        self
    }

    pub(crate) fn city(&self) -> Option<&'a crate::state::City> {
        self.city
    }

    pub(crate) fn state(&self) -> &'a GameState {
        self.state
    }

    pub(crate) fn for_trade(state: &'a GameState, origin: CityId, partner: PlayerId) -> Self {
        let mut ctx = Self::for_city(state, origin).against(Some(partner));
        ctx.friendly = Some(ctx.owner() == partner);
        ctx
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
    pub(crate) fn attached(&self, m: &CompiledModifier) -> bool {
        let plot_city = if m.def.target == TargetKind::Plot {
            self.plot.and_then(|p| self.state.board().city_owner(p))
        } else {
            None
        };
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
                    Founder => crate::progression::religion::benefits::founder_faith(state, player)
                        .and_then(|id| state.religions().get(id))
                        .is_some_and(|r| r.founder_belief == id),
                    // Warrior Monks grants its player trigger to the founder.
                    Follower if target == TargetKind::Player => {
                        founded().is_some_and(|r| r.follower_belief == id)
                    }
                    Follower => self.city.is_some_and(|city| {
                        city.follower_religions(player).any(|faith| {
                            state
                                .religions()
                                .get(faith)
                                .is_some_and(|r| r.follower_belief == id)
                        })
                    }),
                    Worship => local().is_some_and(|r| r.worship == Some(id)),
                    // Missionary Zeal attaches to the founder's units, including
                    // those bought in cities following somebody else's religion.
                    Enhancer if self.combat.is_some() || self.city.is_none() => {
                        crate::progression::religion::benefits::founder_faith(state, player)
                            .and_then(|id| state.religions().get(id))
                            .is_some_and(|r| r.enhancer == Some(id))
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
            ModifierSource::Promotion(_) => true,
            ModifierSource::Unit(kind) => self.unit.is_some_and(|u| u.kind == kind),
        }
    }

    #[inline]
    pub(crate) fn active(&self, m: &CompiledModifier) -> bool {
        self.attached(m) && self.requirements(m)
    }
    pub(super) fn requirements(&self, m: &CompiledModifier) -> bool {
        if let ModifierSource::Building(kind) = m.source
            && let Some(plot) = match m.def.target {
                TargetKind::Plot => self.plot.filter(|&p| self.state.board().is_submerged(p)),
                TargetKind::City if m.def.predicate == Predicate::OnOrAdjacentToCoast => {
                    self.city.map(|c| c.plot)
                }
                _ => None,
            }
            && self
                .state
                .board()
                .excluded_coast_bonuses
                .contains(&(plot, kind))
        {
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
            return Self { adjacency, ..*self }.matches(&m.def.predicate);
        }
        self.matches(&m.def.predicate)
    }

    pub(crate) fn catalog(
        self,
        target: TargetKind,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + use<'a> {
        let modifiers = &self.state.rules().modifiers;
        let grants: &'a [&'static CompiledModifier] = self.grants();
        modifiers
            .slice(target, channel)
            .iter()
            .chain(modifiers.traits(self.player.and_then(|p| p.leader), target, channel))
            .chain(
                grants
                    .iter()
                    .copied()
                    .filter(move |m| m.def.target == target && m.def.channel == channel),
            )
    }
    #[inline]
    pub(crate) fn matching(
        self,
        target: TargetKind,
        channel: Channel,
    ) -> impl Iterator<Item = &'static CompiledModifier> + use<'a> {
        self.catalog(target, channel)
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
    fn promotion_effects_follow_the_unit_across_edits_and_restoration() {
        use c6_core::{PromotionKind::*, UnitId};
        use c6_rules::RuleFlag;
        let mut s = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
        let owner = PlayerId::new(0);
        let id = s.players().get(owner).unwrap().units[1];
        let mut runtime = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut runtime);
        let peer = w.spawn_unit(*w.unit(id));
        let read = |s: &GameState, id: UnitId| {
            let u = s.units().get(id).unwrap();
            let ctx = Evaluation::for_unit(s, u.id);
            let combat = |attacking| {
                let mut fight = ctx;
                fight.combat = Some(CombatEvalFacts {
                    attacking,
                    detached: false,
                    method: None,
                    opponent: None,
                    opponent_fortified: false,
                    opponent_is_barbarian: false,
                    opponent_is_wounded: false,
                    opponent_is_site: false,
                    attacker_plot: u.plot,
                    defender_plot: u.plot,
                });
                assert!(fight.table(TargetKind::Combat).is_some());
                fight.sum_i32(TargetKind::Combat, Channel::CombatStrength)
            };
            (
                ctx.sum_i32(TargetKind::Unit, Channel::ExtraAttacks),
                ctx.has_flag(RuleFlag::MoveAfterAttack),
                combat(true),
                combat(false),
            )
        };
        let before = read(w.state(), id);
        let fork = w.state().clone();
        for p in [EliteGuard, EliteGuard, Ambush, CrewWeapons] {
            w.grant_unit_promotion(id, p.index());
        }
        let boosted = (before.0 + 1, true, before.2 + 20, before.3 + 27);
        assert_eq!(read(w.state(), id), boosted);
        assert_eq!(read(w.state(), peer), before);
        assert_eq!(read(&fork, id), before);
        let saved = serde_json::to_vec(w.state()).unwrap();
        let restored: GameState = serde_json::from_slice(&saved).unwrap();
        assert_eq!(read(&restored, id), boosted);
        w.transfer_unit(id, PlayerId::new(1));
        w.replace_unit_kind(id, c6_core::UnitKind::Archer);
        let transferred = read(w.state(), id);
        w.clear_unit_promotions(id);
        let reset = read(w.state(), id);
        assert_eq!(transferred, (reset.0 + 1, true, reset.2 + 20, reset.3 + 27));
        assert!(!reset.1);
    }

    #[test]
    fn changing_rank_and_training_preserves_independent_grants() {
        use Channel::*;
        use c6_core::{PromotionKind, UnitKind};
        use c6_rules::{Leader, MilitaryFormation::*, RuleFlag, training::Training};
        let mut s = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
        let owner = PlayerId::new(0);
        let id = s.players().get(owner).unwrap().units[1];
        let mut runtime = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut runtime);
        w.set_leader(owner, Some(Leader::Shaka));
        w.replace_unit_kind(id, UnitKind::Warrior);
        let read = |s: &GameState| {
            let u = s.units().get(id).unwrap();
            let ctx = Evaluation::for_unit(s, u.id);
            let stat = |c| ctx.sum_i32(TargetKind::Unit, c);
            (
                [
                    stat(FormationStrength),
                    stat(BombardFormationStrength),
                    stat(AntiAirStrength),
                ],
                stat(MovementAllowance),
                ctx.experience_q8(),
                ctx.has_flag(RuleFlag::IgnoreHills),
            )
        };
        let (_, moves, xp, _) = read(w.state());
        w.grant_unit_promotion(id, PromotionKind::GdrAaDefense.index());
        w.grant_unit_promotion(id, PromotionKind::Alpine.index());
        w.set_unit_formation(id, Corps);
        assert_eq!(read(w.state()).0, [15, 10, 47]);
        w.set_unit_formation(id, Army);
        w.set_unit_sea_movement(id, 2);
        w.add_unit_sea_movement(id, 1);
        w.set_unit_experience_percent(id, 1);
        for t in [
            Training::Alpine,
            Training::MysteriousCurrents,
            Training::Timur,
            Training::Timur,
        ] {
            w.add_unit_training(id, t);
        }
        let boosted = ([22, 17, 47], moves + 4, xp + 66, true);
        assert_eq!(read(w.state()), boosted);
        let restored: GameState =
            serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
        assert_eq!(read(&restored), boosted);
        w.set_unit_training(id, Default::default());
        w.set_unit_formation(id, Single);
        assert_eq!(read(w.state()), ([0, 0, 40], moves + 3, xp + 2, true));
        w.clear_unit_promotions(id);
        assert_eq!(read(w.state()), ([0, 0, 0], moves + 3, xp + 2, false));
        w.transfer_unit(id, PlayerId::new(1));
        let clean = w.spawn_unit(*w.unit(id));
        for ch in [MovementAllowance, ExperiencePercent] {
            assert_eq!(
                unit_bonus(w.state(), w.unit(id), ch),
                unit_bonus(w.state(), w.unit(clean), ch)
            );
        }
    }

    #[test]
    fn changing_empire_effects_keeps_training_and_reverses_dedication_grants() {
        use c6_core::{TechKind, UnitKind};
        use c6_rules::{Age, Dedication};
        let mut s = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
        let owner = PlayerId::new(0);
        let id = s.players().get(owner).unwrap().units[1];
        let mut runtime = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut runtime);
        w.replace_unit_kind(id, UnitKind::Galley);
        w.set_unit_sea_movement(id, 2);
        let moves = |s: &GameState| {
            Evaluation::for_unit(s, id).sum_i32(TargetKind::Unit, Channel::MovementAllowance)
        };
        let before = moves(w.state());
        w.grant_tech(owner, TechKind::Mathematics);
        w.set_age(owner, Age::Golden);
        w.set_dedication(owner, Dedication::HicSuntDracones);
        assert_eq!(moves(w.state()), before + 3);
        w.clear_dedications(owner);
        assert_eq!(moves(w.state()), before + 1);
        w.replace_unit_kind(id, UnitKind::Fighter);
        w.set_unit_experience_percent(id, 17);
        let xp = |s: &GameState| Evaluation::for_unit(s, id).experience_q8();
        let before = xp(w.state());
        w.set_dedication(owner, Dedication::SkyAndStars);
        assert_eq!(xp(w.state()), before + 256);
        w.set_age(owner, Age::Normal);
        assert_eq!(xp(w.state()), before);
    }

    #[test]
    fn cached_totals_match_catalog_after_edits() {
        let rules = c6_rules::stock_rules();
        let mut state = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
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
            w.set_city_building_present(city, nth(&all.buildings, step).kind, true);
            if step % 3 == 0 {
                w.set_city_building_pillaged(city, nth(&all.buildings, step / 2).kind, true);
            };
            w.replace_unit_kind(uid, nth(&all.units, step).kind);
            w.clear_unit_promotions(uid);
            w.grant_unit_promotion(uid, nth(&all.promotions, step * 2).kind.index());
            w.set_active_policies(
                owner,
                vec![
                    nth(&all.policies, step).kind,
                    nth(&all.policies, step * 3).kind,
                ],
            );
            w.set_government(owner, nth(&all.governments, step).kind);
            w.claim_pantheon(owner, nth(&all.beliefs, step).id);
            let s = w.state();
            for ctx in [
                Evaluation::for_player(s, owner),
                Evaluation::for_city(s, city),
                Evaluation::for_unit(s, uid),
            ] {
                if ctx.city.is_some() {
                    let mut order = ctx;
                    order.target = Some(nth(&all.units, step).kind);
                    for channel in [
                        Channel::UnitProductionPercent,
                        Channel::Amenities,
                        Channel::TourismFlat,
                        Channel::GreatPersonFlat,
                    ] {
                        assert_eq!(
                            order.city_sources(channel).collect::<Vec<_>>(),
                            order
                                .matching(TargetKind::City, channel)
                                .collect::<Vec<_>>(),
                            "step {step}, {channel:?}"
                        );
                    }
                }
                for &(target, channel) in &hooks {
                    let actual: Vec<_> = ctx.matching(target, channel).collect();
                    assert_eq!(
                        ctx.sum_i32(target, channel),
                        ctx.scalar_rows(channel, 0, actual.iter().copied(), |_, _| {}),
                        "step {step}, {target:?} {channel:?}"
                    );
                    let expected = ctx.sum_entries(actual.iter().copied(), channel, None);
                    assert_eq!(
                        ctx.sum_yields(target, channel),
                        expected,
                        "step {step}, {target:?} {channel:?}"
                    );
                    matched += actual.len();
                }
            }
        }
        assert!(matched > 1000, "{matched}");
    }
}
