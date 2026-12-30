//! Single unified modifier evaluator for c6-sim.
//! Ordinary reads combine settled contributions with live requirements.

pub(crate) use evaluation::district_bonus;
mod conversions;
mod plots;
mod resources;
use crate::state::{GameState, PlayerKind};
use c6_core::{CityId, EntityId, PlayerId, PlotId, Yields};
use c6_rules::{
    AttackMode, Channel, CompiledModifier, CompiledRules, ModifierOp, ModifierSource, Predicate,
    TargetKind,
};
mod tables;
pub(crate) use tables::Effects;
mod evaluation;
pub use evaluation::Evaluation;

pub(crate) use resources::{LocalResources, improved_types, specialties};

#[derive(Clone, Copy, Debug)]
pub struct CombatEvalFacts<'r> {
    pub attacking: bool,
    pub detached: bool,
    pub method: Option<AttackMode>,
    pub opponent: Option<&'r c6_rules::UnitDef>,
    pub opponent_fortified: bool,
    pub opponent_is_barbarian: bool,
    pub opponent_is_wounded: bool,
    pub opponent_is_site: bool,
    pub attacker_plot: PlotId,
    pub defender_plot: PlotId,
}

mod movement;
pub(crate) use movement::{MovementSite, movement_bonuses};
mod conditions;
#[inline]
pub fn unit_bonus(
    rules: &CompiledRules,
    state: &GameState,
    u: &crate::state::Unit,
    channel: Channel,
) -> i32 {
    let training = match channel {
        Channel::ExperiencePercent => {
            let grants = state.unit_grants(u.id);
            grants.experience_percent + grants.training.xp_bonus()
        }
        Channel::MovementAllowance => state.unit_grants(u.id).movement(),
        Channel::Healing => state.unit_grants(u.id).training.healing(),
        _ => 0,
    };
    let value =
        training + Evaluation::for_unit(rules, state, u, u.plot).sum_i32(TargetKind::Unit, channel);
    if channel == Channel::WoundPenaltyDiscount {
        value.min(100)
    } else {
        value
    }
}

#[inline]
pub fn has_ability(
    rules: &CompiledRules,
    state: &GameState,
    u: &crate::state::Unit,
    flag: c6_rules::RuleFlag,
) -> bool {
    if flag == c6_rules::RuleFlag::IgnoreHills && state.unit_grants(u.id).training.ignores_hills() {
        return true;
    }
    let leader = state.players().get(u.owner).and_then(|p| p.leader);
    if !rules
        .modifiers
        .may_grant_unit_flag(leader, flag, &u.promotions, u.kind)
    {
        return false;
    }
    Evaluation::for_unit(rules, state, u, u.plot).has_flag(flag)
}

impl Evaluation<'_, '_> {
    pub fn has_flag(&self, flag: c6_rules::RuleFlag) -> bool {
        if let Some(table) = self.abilities() {
            return table.flags.contains(flag as usize)
                || table
                    .flag_checks
                    .iter()
                    .any(|&(f, m)| f == flag && self.active(m));
        }
        self.rules
            .modifiers
            .flags(self.player.and_then(|p| p.leader), flag)
            .any(|m| self.active(m))
    }
}
mod production;

fn on_or_adjacent_to_coast(state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    let coast = |p| b.terrain(p) == c6_rules::Terrain::Coast;
    coast(plot)
        || b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(coast)
}

pub(crate) fn coastal_wonders<'a>(
    state: &'a GameState,
    city: &'a crate::state::City,
) -> impl Iterator<Item = (usize, PlotId)> + 'a {
    city.wonder_districts
        .iter()
        .copied()
        .filter(|&(_, p)| on_or_adjacent_to_coast(state, p))
}

/// Sum scalar modifiers for `(target, channel)`.
impl Evaluation<'_, '_> {
    pub fn sum_i32(&self, target: TargetKind, channel: Channel) -> i32 {
        if let Some(table) = self.table(target) {
            return self.scalar_rows(
                channel,
                table.scalars[channel as usize],
                table.live(*self, channel),
                |_, _| {},
            );
        }
        self.scalar_contributions(target, channel, |_, _| {})
    }
    pub(crate) fn scalar_contributions(
        &self,
        target: TargetKind,
        channel: Channel,
        record: impl FnMut(&CompiledModifier, i32),
    ) -> i32 {
        self.scalar_rows(channel, 0, self.matching(target, channel), record)
    }
    fn scalar_rows<'m>(
        &self,
        channel: Channel,
        mut total: i32,
        rows: impl Iterator<Item = &'m CompiledModifier>,
        mut record: impl FnMut(&CompiledModifier, i32),
    ) -> i32 {
        let (rules, state) = (self.rules, self.state);
        for m in rows {
            let before = total;
            match m.def.op {
                ModifierOp::HandicapScale { base, origin, step } => {
                    if let Some(d) = self.player.and_then(|p| p.difficulty()) {
                        total += base + step * (d as i32 - origin as i32);
                    }
                }
                ModifierOp::ResourceDiversity(class, amount) => {
                    total += amount * improved_types(self, Some(class)).count() as i32;
                }
                ModifierOp::PerCompletedDistrict(role, amount) => {
                    if let Some(city) = self.city {
                        total += amount
                            * city
                                .districts
                                .iter()
                                .filter_map(|&id| state.districts().get(id))
                                .filter(|d| d.completed && rules.district(d.kind).role == role)
                                .count() as i32;
                    }
                }
                ModifierOp::PerCoastalWonder(amount) => {
                    if let Some(city) = self.city {
                        total += amount * coastal_wonders(state, city).count() as i32;
                    }
                }
                ModifierOp::ImprovementAmenities(k, radius, types) => {
                    let Some(center) = state
                        .operating_wonder_city(k)
                        .and_then(|id| state.cities().get(id))
                        .and_then(|c| {
                            c.territory
                                .iter()
                                .copied()
                                .find(|&p| state.board().wonder(p) == Some(k))
                        })
                    else {
                        continue;
                    };
                    if let Some(c) = self.city {
                        total += c
                            .territory
                            .iter()
                            .filter(|&&p| {
                                state
                                    .board()
                                    .improvement(p)
                                    .is_some_and(|i| types.contains(&i))
                                    && !state.board().is_improvement_pillaged(p)
                                    && state.board().geometry().distance(p, center) <= radius
                            })
                            .count() as i32;
                    }
                }
                ModifierOp::PerHighestAllianceLevel(pct) => {
                    let strongest = state
                        .living_allies(self.owner())
                        .map(|(id, _)| {
                            state
                                .diplomacy()
                                .get(self.owner(), id)
                                .alliance_level(state.game_speed())
                        })
                        .max()
                        .unwrap_or(0);
                    total += pct * i32::from(strongest);
                }
                ModifierOp::PerTechCompletion(k, pct) => total += self.tech_completions(k) * pct,
                ModifierOp::ParkAmenities => {
                    if let Some(city) = self.city {
                        total += i32::from(city.park_amenities);
                    }
                }
                ModifierOp::BankruptcyAmenities => {
                    let loss = self.player.map_or(0, |p| i32::from(p.bankruptcy_amenities));
                    total = total.saturating_sub(loss);
                }
                // Resources::ChangeResourceStockpileCap scales each source separately.
                ModifierOp::Add(v) if channel == Channel::StockpileCapacity => {
                    total = total.saturating_add(state.game_speed().adjust(v))
                }
                ModifierOp::Add(v) | ModifierOp::AddPercent(v) => total = total.saturating_add(v),
                _ => {}
            }
            record(m, total.wrapping_sub(before));
        }
        total
    }

    /// Sum flat `AddYields(y)` modifiers for `(target, channel)`.
    #[inline]
    pub fn sum_yields(&self, target: TargetKind, channel: Channel) -> Yields {
        YieldBatch::new(self.rules, self.state).sum(target, channel, self)
    }
}
/// Reuse derived counts across the player and every city in a single
/// activation. The borrowed state cannot change until the batch is dropped.
pub(crate) struct YieldBatch<'a> {
    rules: &'a CompiledRules,
    state: &'a GameState,
    religion: conversions::ReligionCounts,
    envoys: Option<(c6_core::PlayerId, crate::economy::envoys::Schedule)>,
}

impl<'a> YieldBatch<'a> {
    pub fn new(rules: &'a CompiledRules, state: &'a GameState) -> Self {
        Self {
            rules,
            state,
            religion: Default::default(),
            envoys: None,
        }
    }

    pub(crate) fn envoy_yields(
        &mut self,
        c: &crate::state::City,
        order: Option<crate::state::ProductionItem>,
    ) -> (c6_core::Yields, c6_core::Yields, i32) {
        if self
            .envoys
            .as_ref()
            .is_none_or(|(owner, _)| *owner != c.owner)
        {
            self.envoys = Some((
                c.owner,
                crate::economy::envoys::Schedule::new(self.rules, self.state, c.owner),
            ));
        }
        self.envoys.as_ref().unwrap().1.yields(self.rules, c, order)
    }

    pub fn snapshot(&self) -> (&'a CompiledRules, &'a GameState) {
        (self.rules, self.state)
    }

    pub fn sum(&mut self, target: TargetKind, channel: Channel, ctx: &Evaluation) -> Yields {
        let eval = *ctx;
        if let Some(table) = eval.table(target) {
            let base = table
                .yields
                .iter()
                .find(|e| e.0 == channel)
                .map_or(Yields::ZERO, |e| e.1);
            return base + self.sum_entries(eval, table.live(eval, channel), channel, None);
        }
        self.sum_entries(eval, eval.matching(target, channel), channel, None)
    }

    pub(crate) fn sum_entries<'r>(
        &mut self,
        eval: Evaluation<'_, '_>,
        entries: impl Iterator<Item = &'r CompiledModifier>,
        channel: Channel,
        observed: Option<(LocalResources, u8)>,
    ) -> Yields {
        let rules = self.rules;
        let state = self.state;
        let mut total = Yields::ZERO;
        let mut deposits = observed.map(|d| d.0);
        for m in entries {
            match m.def.op {
                ModifierOp::AddYields(y) => total += y,
                ModifierOp::HandicapYields { origin, step } => {
                    if let Some(d) = eval.player.and_then(|p| p.difficulty()) {
                        total += step.scale_percent((d as i32 - origin as i32 - 1) * 100);
                    }
                }
                ModifierOp::PerMajorTradingPartner(y) => {
                    if let Some(city) = eval.city.map(|c| c.id) {
                        let mut partners = c6_core::BitMask64::default();
                        for (_, route) in state.trade_routes().iter() {
                            if route.origin == city
                                && let Some(dest) = state.cities().get(route.destination)
                                && dest.owner != eval.owner()
                                && !partners.contains(dest.owner.index())
                                && state.players().get(dest.owner).is_some_and(|p| {
                                    p.alive && p.kind == crate::state::PlayerKind::Major
                                })
                            {
                                partners.insert(dest.owner.index());
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PerOriginFollower(y) => {
                    if let Some(origin) = eval.city
                        && let Some(owner) = state.players().get(origin.owner)
                        && let Some(religion) = owner.religion.or_else(|| {
                            crate::progression::culture::majority_religion(state, owner)
                        })
                    {
                        total += y.scale_percent((i32::from(origin.followers(religion)) - 1) * 100);
                    }
                }
                ModifierOp::PerOriginSpecialtyDistrict(y) | ModifierOp::PerSpecialtyDistrict(y) => {
                    let trade = channel == Channel::TradeSent;
                    let count = if trade && matches!(m.def.op, ModifierOp::PerSpecialtyDistrict(_))
                    {
                        observed.map(|d| d.1).or_else(|| {
                            let (_, city) = state.city_at_plot(eval.plot?)?;
                            Some(resources::specialties(rules, state, city, true))
                        })
                    } else {
                        eval.city
                            .map(|city| resources::specialties(rules, state, city, trade))
                    };
                    for _ in 0..count.unwrap_or_default() {
                        total += y;
                    }
                }
                ModifierOp::PerReligion(metric, y) => {
                    let scale = self
                        .religion
                        .scale_percent(rules, state, eval.owner(), metric);
                    total += y.scale_percent(scale - 100);
                }
                // Player::Trade compares distinct techs and civics against a
                // major partner. Partial groups round up independently.
                ModifierOp::TradeProgressDifference(n) => {
                    if let Some(origin) = eval.player
                        && let Some(other) = eval
                            .plot
                            .and_then(|p| state.board().owner(p))
                            .and_then(|owner| state.players().get(owner))
                        && other.kind == PlayerKind::Major
                    {
                        let grant = |delta: u32| delta.div_ceil(u32::from(n)) as i32 * 100;
                        total.science +=
                            grant(other.techs.count().saturating_sub(origin.techs.count()));
                        total.culture +=
                            grant(other.civics.count().saturating_sub(origin.civics.count()));
                    }
                }
                ModifierOp::PerDestinationResource(class, y) if channel == Channel::TradeSent => {
                    if deposits.is_none()
                        && let Some((_, city)) = eval.plot.and_then(|p| state.city_at_plot(p))
                    {
                        deposits = Some(LocalResources::count(rules, state, city));
                    }
                    if let Some(counts) = deposits {
                        for _ in 0..counts.get(class) {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerOriginResource(class, y)
                | ModifierOp::PerDestinationResource(class, y) => {
                    if let Some(city) = eval.city {
                        for _ in 0..LocalResources::count(rules, state, city).get(class) {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerFlatOriginTerrain(_, y)
                | ModifierOp::PerDestinationImprovement(_, y) => {
                    let city = if channel == Channel::TradeSent
                        && matches!(m.def.op, ModifierOp::PerDestinationImprovement(..))
                    {
                        eval.plot
                            .and_then(|p| state.city_at_plot(p))
                            .map(|(_, city)| city)
                    } else {
                        eval.city
                    };
                    if let Some(city) = city {
                        let b = state.board();
                        for p in resources::assigned_plots(state, city) {
                            let applies = match m.def.op {
                                ModifierOp::PerFlatOriginTerrain(terrain, _) => {
                                    b.terrain(p) == terrain && !b.is_hills(p)
                                }
                                ModifierOp::PerDestinationImprovement(kind, _) => {
                                    b.improvement(p) == Some(kind)
                                }
                                _ => unreachable!(),
                            };
                            if applies {
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PerEarnedGreatPerson { percent, cap } => {
                    let n = state
                        .great_people()
                        .past
                        .iter()
                        .filter(|entry| {
                            entry
                                .recipient
                                .is_some_and(|(owner, _)| owner == eval.owner())
                        })
                        .count() as i32;
                    let capped = |v: i32| (v * n).min(cap);
                    total += Yields {
                        food: capped(percent.food),
                        production: capped(percent.production),
                        gold: capped(percent.gold),
                        science: capped(percent.science),
                        culture: capped(percent.culture),
                        faith: capped(percent.faith),
                    };
                }
                ModifierOp::PerImprovedResourceType(class, y) => {
                    for _ in 0..improved_types(&eval, class).count() {
                        total += y;
                    }
                }
                ModifierOp::PerCityTerrainPair(t, y) => {
                    // CalculateYieldPerTerrainType counts assigned plots, worked
                    // or idle, in the first three rings and floors the total.
                    if let Some(city) = eval.city {
                        let board = state.board();
                        let count = city
                            .territory
                            .iter()
                            .filter(|&&p| {
                                board.terrain(p) == t
                                    && board.city_owner(p) == Some(city.id)
                                    && board.geometry().distance(city.plot, p)
                                        <= crate::economy::CITY_WORK_RADIUS
                            })
                            .count();
                        for _ in 0..count / 2 {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerTerritoryTerrain(t, y) => {
                    if let Some(city) = eval.city {
                        for &p in &city.territory {
                            if state.board().terrain(p) == t {
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PoweredBuildingBonus(extra) => {
                    if let Some(city) = eval.city {
                        for i in city
                            .buildings
                            .iter_ones()
                            .filter(|&i| !city.pillaged_buildings.contains(i))
                        {
                            for effect in &rules.buildings[i].modifiers {
                                if effect.predicate == Predicate::CityPowered
                                    && let ModifierOp::AddYields(y) = effect.op
                                {
                                    let boost = |v: i32| if v > 0 { extra } else { 0 };
                                    total += Yields::whole(
                                        boost(y.food),
                                        boost(y.production),
                                        boost(y.gold),
                                        boost(y.science),
                                        boost(y.culture),
                                        boost(y.faith),
                                    );
                                }
                            }
                        }
                    }
                }
                ModifierOp::PerForeignRoutePassingThrough(y) => {
                    if let Some(c) = eval.city {
                        total +=
                            y.scale_percent((c.foreign_routes_passing_through as i32 - 1) * 100);
                    }
                }
                ModifierOp::PerPopulation(y) => {
                    if let Some(c) = eval.city {
                        total += y.scale_percent((i32::from(c.population) - 1) * 100);
                    }
                }
                ModifierOp::PerEnvoy(y) => {
                    for (id, p) in state.players().iter() {
                        if p.alive && p.kind == PlayerKind::CityState {
                            let count = state.effective_envoys(eval.owner(), id);
                            total += y.scale_percent((count - 1) * 100);
                        }
                    }
                }
                ModifierOp::PerSuzerainty(y) => {
                    for (id, p) in state.players().iter() {
                        if p.alive
                            && p.kind == PlayerKind::CityState
                            && state.suzerain(id) == Some(eval.owner())
                        {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerAdjacentTerrainPair(t, y) => {
                    if let Some(plot) = eval.plot {
                        let pairs = state
                            .board()
                            .geometry()
                            .neighbors_raw(plot)
                            .into_iter()
                            .filter_map(|p| p.into_option())
                            .filter(|&p| state.board().terrain(p) == t)
                            .count()
                            / 2;
                        for _ in 0..pairs {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerAdjacentFeature(_, y) | ModifierOp::PerAdjacentTerrain(_, y) => {
                    if let Some(plot) = eval.plot.or_else(|| eval.city.map(|c| c.plot)) {
                        for p in state
                            .board()
                            .geometry()
                            .neighbors_raw(plot)
                            .into_iter()
                            .filter_map(PlotId::into_option)
                        {
                            match m.def.op {
                                ModifierOp::PerAdjacentFeature(f, _)
                                    if state.board().feature(p) == f =>
                                {
                                    total += y
                                }
                                ModifierOp::PerAdjacentTerrain(t, _)
                                    if state.board().terrain(p) == t =>
                                {
                                    total += y
                                }
                                _ => {}
                            }
                        }
                    }
                }
                ModifierOp::GreatWorks => {
                    if let Some(city) = eval.city {
                        total += crate::progression::works::owner_output(rules, state, city).0;
                    }
                }
                ModifierOp::PerWonder(y) => {
                    if let Some(c) = eval.city {
                        for &plot in &c.territory {
                            if state.board().operating_wonder(plot).is_some() {
                                total += y;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        total
    }
}

#[inline]
pub fn is_barbarian_player(state: &GameState, player: PlayerId) -> bool {
    state
        .players()
        .get(player)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_rows_match_full_source_scan_for_every_promotion() {
        let stock = c6_rules::stock_rules();
        let mut defs = stock.rules.clone();
        defs.global_modifiers.push(c6_rules::ModifierDef {
            target: TargetKind::Unit,
            channel: Channel::MovementAllowance,
            predicate: Predicate::All(vec![
                Predicate::Not(Box::new(Predicate::EnemyTerritory)),
                Predicate::Any(vec![
                    Predicate::FriendlyTerritory,
                    Predicate::EnemyTerritory,
                ]),
            ]),
            op: ModifierOp::Add(3),
        });
        let rules = CompiledRules::new(defs);
        let mut state = crate::Simulator::new_stock(Default::default()).snapshot();
        let owner = PlayerId::new(0);
        let uid = state.players().get(owner).unwrap().units[0];
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        *w.player_mut(owner).unwrap().active_policies_mut() =
            rules.rules.policies.iter().map(|p| p.kind).collect();
        for promotion in
            std::iter::once(None).chain(rules.rules.promotions.iter().map(|p| Some(p.kind)))
        {
            w.edit_unit(uid, |u| {
                u.promotions = Default::default();
                if let Some(p) = promotion {
                    u.promotions.insert(p.index());
                }
            });
            let s = w.state();
            let u = s.units().get(uid).unwrap();
            let leader = s.players().get(owner).unwrap().leader;
            let target = TargetKind::Unit;
            let channel = Channel::MovementAllowance;
            for (i, actual) in movement_bonuses(&rules, s, u).into_iter().enumerate() {
                let mut ctx = Evaluation::for_unit(&rules, s, u, u.plot);
                ctx.movement = Some(MovementSite::ROWS[i]);
                let expected = rules
                    .modifiers
                    .slice(target, channel)
                    .iter()
                    .chain(rules.modifiers.traits(leader, target, channel))
                    .filter(|m| ctx.active(m))
                    .fold(0i32, |v, m| match m.def.op {
                        ModifierOp::Add(n) => v.saturating_add(n),
                        _ => unreachable!(),
                    });
                assert_eq!(actual, expected, "row {i}, {promotion:?}");
            }
        }
    }
}
