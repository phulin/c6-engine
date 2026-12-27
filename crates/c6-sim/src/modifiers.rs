//! Single unified modifier evaluator for c6-sim.
//! Evaluates `CompiledRules::modifiers` in O(bucket_size) with zero allocations.

mod conversions;
mod plots;
mod resources;
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId, Yields};
use c6_rules::{
    AttackMode, Channel, CompiledModifier, CompiledRules, ModifierOp, ModifierSource, Predicate,
    TargetKind, UnitClass,
};
use c6_state::{GameState, PlayerKind};
pub(crate) use plots::PlotSources;
pub(crate) use resources::LocalResources;

#[derive(Clone, Copy, Debug)]
pub struct EvalContext {
    pub player: PlayerId,
    pub foreign_player: Option<PlayerId>,
    pub city: Option<CityId>,
    pub unit: Option<UnitId>,
    pub plot: Option<PlotId>,
    /// Hypothetical turn start for movement planning, including remembered borders.
    pub friendly_territory: Option<bool>,
    /// Restrict local unit auras when evaluating a proposed tactical position.
    pub aura_observer: Option<PlayerId>,
    pub enemy_territory: Option<bool>,
    pub adjacency: i32,
    pub work: Option<c6_rules::WorkKind>,
    /// Optional target unit class/era when evaluating production or combat.
    pub target_unit_kind: Option<c6_core::UnitKind>,
    /// Forecasts may evaluate a different item from the one in the queue.
    pub production: Option<c6_state::ProductionItem>,
    pub combat: Option<CombatEvalFacts>,
    pub great_person: Option<c6_rules::GreatPersonClass>,
}

#[derive(Clone, Copy, Debug)]
pub struct CombatEvalFacts {
    /// Only tactical projections restrict site data to an observer.
    pub observer: Option<PlayerId>,
    pub attacking: bool,
    /// A ship parked by a projected landing has left its escort.
    pub detached: bool,
    /// Air support selection precedes the specific melee or ranged exchange.
    pub method: Option<AttackMode>,
    pub opponent_owner: Option<PlayerId>,
    pub opponent_era: Option<c6_rules::Era>,
    pub opponent_class: Option<UnitClass>,
    pub opponent_domain: Option<c6_rules::Domain>,
    pub opponent_anti_air: bool,
    pub opponent_fortified: bool,
    pub opponent_is_barbarian: bool,
    pub opponent_is_wounded: bool,
    pub opponent_is_site: bool,
    pub attacker_plot: PlotId,
    pub defender_plot: PlotId,
}

impl EvalContext {
    pub fn for_player(player: PlayerId) -> Self {
        Self {
            player,
            foreign_player: None,
            city: None,
            unit: None,
            plot: None,
            friendly_territory: None,
            aura_observer: None,
            enemy_territory: None,
            adjacency: 0,
            work: None,
            target_unit_kind: None,
            production: None,
            combat: None,
            great_person: None,
        }
    }

    pub fn for_city(player: PlayerId, city: CityId) -> Self {
        Self {
            player,
            foreign_player: None,
            city: Some(city),
            unit: None,
            plot: None,
            friendly_territory: None,
            aura_observer: None,
            enemy_territory: None,
            adjacency: 0,
            work: None,
            target_unit_kind: None,
            production: None,
            combat: None,
            great_person: None,
        }
    }

    pub fn for_unit(player: PlayerId, unit: UnitId, plot: PlotId) -> Self {
        Self {
            player,
            foreign_player: None,
            city: None,
            unit: Some(unit),
            plot: Some(plot),
            friendly_territory: None,
            aura_observer: None,
            enemy_territory: None,
            adjacency: 0,
            work: None,
            target_unit_kind: None,
            production: None,
            combat: None,
            great_person: None,
        }
    }
}

#[inline]
fn source_is_active(state: &GameState, ctx: &EvalContext, source: ModifierSource) -> bool {
    let Some(player) = state.players().get(ctx.player) else {
        return false;
    };
    match source {
        // Compiled trait slices are selected by the actor's leader before evaluation.
        ModifierSource::Global | ModifierSource::Leader(_) | ModifierSource::Civilization(_) => {
            true
        }
        ModifierSource::Belief(id, kind) => {
            use c6_rules::BeliefKind::*;
            let founded = || player.religion.and_then(|rid| state.religions().get(rid));
            let local = || {
                ctx.city
                    .and_then(|cid| state.cities().get(cid))
                    .and_then(|c| c.majority_religion())
                    .and_then(|rid| state.religions().get(rid))
            };
            match kind {
                Pantheon => player.pantheon == Some(id),
                Founder => founded().is_some_and(|r| r.founder_belief == id),
                Follower => local().is_some_and(|r| r.follower_belief == id),
                Worship => local().is_some_and(|r| r.worship == Some(id)),
                Enhancer if ctx.combat.is_some() || (ctx.city.is_none() && ctx.unit.is_none()) => {
                    founded().is_some_and(|r| r.enhancer == Some(id))
                }
                Enhancer => ctx
                    .unit
                    .and_then(|u| state.units().get(u))
                    .and_then(|u| u.religion)
                    .and_then(|rid| state.religions().get(rid))
                    .or_else(local)
                    .is_some_and(|r| r.enhancer == Some(id)),
            }
        }
        ModifierSource::Policy(kind) => player.has_policy(kind),
        ModifierSource::Government(kind) => player.government == kind,
        ModifierSource::EmpireBuilding(kind) => player.cities.iter().any(|&id| {
            state
                .cities()
                .get(id)
                .is_some_and(|c| c.has_operating_building(kind))
        }),
        ModifierSource::Building(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| c.has_operating_building(kind)),
        ModifierSource::District(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| {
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
            .is_some_and(|c| c.owner == ctx.player),
        ModifierSource::Promotion(kind) => ctx
            .unit
            .and_then(|uid| state.units().get(uid))
            .is_some_and(|u| u.has_promotion(kind)),
        ModifierSource::Unit(kind) => ctx
            .unit
            .and_then(|uid| state.units().get(uid))
            .is_some_and(|u| u.kind == kind),
    }
}

/// Evaluate all three navigation refill rows together. Source eligibility
/// never depends on the hypothetical territory. Keep per-row evaluation
/// for compound predicates that can observe one of the two overrides.
pub(crate) fn movement_bonuses(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
) -> [i32; 3] {
    fn depends_on_territory(pred: &Predicate) -> bool {
        match pred {
            Predicate::FriendlyTerritory | Predicate::EnemyTerritory => true,
            Predicate::All(list) | Predicate::Any(list) => list.iter().any(depends_on_territory),
            Predicate::Not(inner) => depends_on_territory(inner),
            _ => false,
        }
    }
    let target = TargetKind::Unit;
    let channel = Channel::MovementAllowance;
    let leader = state.players().get(u.owner).and_then(|p| p.leader);
    let mut ctx = EvalContext::for_unit(u.owner, u.id, u.plot);
    let mut total = [state.unit_grants(u.id).training.movement(); 3];
    let shared = rules
        .modifiers
        .candidates(target, channel, Some(&u.promotions));
    for m in shared
        .iter()
        .chain(rules.modifiers.traits(leader, target, channel))
    {
        let ModifierOp::Add(n) = m.def.op else {
            continue;
        };
        if !source_is_active(state, &ctx, m.source) {
            continue;
        }
        if depends_on_territory(&m.def.predicate) {
            for (i, v) in total.iter_mut().enumerate() {
                ctx.friendly_territory = Some(i == 1);
                ctx.enemy_territory = Some(i == 2);
                if predicate_matches(rules, state, &ctx, &m.def.predicate) {
                    *v = v.saturating_add(n);
                }
            }
        } else if predicate_matches(rules, state, &ctx, &m.def.predicate) {
            for v in &mut total {
                *v = v.saturating_add(n);
            }
        }
    }
    total
}

mod conditions;
pub use conditions::predicate_matches;
#[inline]
pub(crate) fn matching_modifiers<'r>(
    rules: &'r CompiledRules,
    state: &'r GameState,
    target: TargetKind,
    channel: Channel,
    ctx: &'r EvalContext,
) -> impl Iterator<Item = &'r CompiledModifier> + 'r {
    let entries = rules.modifiers.candidates(
        target,
        channel,
        ctx.unit
            .and_then(|id| state.units().get(id))
            .map(|u| &u.promotions),
    );
    entries
        .iter()
        .chain(rules.modifiers.traits(
            state.players().get(ctx.player).and_then(|p| p.leader),
            target,
            channel,
        ))
        .filter(move |m| active(rules, state, ctx, m))
}

#[inline]
pub(crate) fn active(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    m: &CompiledModifier,
) -> bool {
    let active = match m.source {
        ModifierSource::Building(_) if m.def.target == TargetKind::Plot => plots::source(
            state,
            ctx,
            ctx.plot.and_then(|p| state.board().city_owner(p)),
            m.source,
        ),
        ModifierSource::Building(kind) if m.def.target == TargetKind::Player => {
            state.players().get(ctx.player).is_some_and(|p| {
                p.cities.iter().any(|&id| {
                    state
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.has_operating_building(kind))
                })
            })
        }
        _ => source_is_active(state, ctx, m.source),
    };
    active && predicate_matches(rules, state, ctx, &m.def.predicate)
}

#[inline]
pub fn unit_bonus(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    channel: Channel,
) -> i32 {
    let training = match channel {
        Channel::ExperiencePercent => {
            let grants = state.unit_grants(u.id);
            grants.experience_percent + grants.training.xp_bonus()
        }
        Channel::MovementAllowance => state.unit_grants(u.id).training.movement(),
        Channel::Healing => state.unit_grants(u.id).training.healing(),
        _ => 0,
    };
    if !rules.modifiers.may_modify_unit(channel, &u.promotions)
        && rules
            .modifiers
            .traits(
                state.players().get(u.owner).and_then(|p| p.leader),
                TargetKind::Unit,
                channel,
            )
            .is_empty()
    {
        return training;
    }
    let value = training
        + sum_i32(
            rules,
            state,
            TargetKind::Unit,
            channel,
            &EvalContext::for_unit(u.owner, u.id, u.plot),
        );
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
    u: &c6_state::Unit,
    flag: c6_rules::RuleFlag,
) -> bool {
    if flag == c6_rules::RuleFlag::IgnoreHills && state.unit_grants(u.id).training.ignores_hills() {
        return true;
    }
    let leader = state.players().get(u.owner).and_then(|p| p.leader);
    if !rules
        .modifiers
        .may_grant_unit_flag(leader, flag, &u.promotions, || {
            state
                .units()
                .get(u.id)
                .filter(|actual| actual.promotions == u.promotions)
                .map(|actual| actual.kind)
        })
    {
        return false;
    }
    let ctx = EvalContext::for_unit(u.owner, u.id, u.plot);
    rules
        .modifiers
        .flags(leader, flag)
        .any(|m| active(rules, state, &ctx, m))
}

#[inline]
pub fn has_flag(
    rules: &CompiledRules,
    state: &GameState,
    flag: c6_rules::RuleFlag,
    ctx: &EvalContext,
) -> bool {
    let leader = state.players().get(ctx.player).and_then(|p| p.leader);
    rules
        .modifiers
        .flags(leader, flag)
        .any(|m| active(rules, state, ctx, m))
}

/// XP2 applies each production modifier to the multiplier in Q8. Negative
/// percentages also round toward negative infinity when stored.
pub(crate) fn production_bonus_q8(
    rules: &CompiledRules,
    state: &GameState,
    channel: Channel,
    ctx: &EvalContext,
) -> i32 {
    matching_modifiers(rules, state, TargetKind::City, channel, ctx)
        .map(|m| match m.def.op {
            ModifierOp::PerTechCompletion(k, pct) => {
                tech_completions(state, ctx, k) * (pct * 256).div_euclid(100)
            }
            ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
            _ => 0,
        })
        .sum()
}

fn tech_completions(s: &GameState, ctx: &EvalContext, k: c6_core::TechKind) -> i32 {
    s.players()
        .get(ctx.player)
        .filter(|p| p.has_tech(k))
        .map_or(0, |p| 1 + p.repeated_techs as i32)
}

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

/// CountLocalResourceTypes uses visible resources assigned to this city in
/// its three rings. Any intact improvement qualifies. Districts do not count.
pub(crate) fn improved_types(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    class: Option<c6_rules::ResourceClass>,
) -> c6_core::BitMask64 {
    let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) else {
        return c6_core::BitMask64::EMPTY;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return c6_core::BitMask64::EMPTY;
    };
    let board = state.board();
    let mut counted = c6_core::BitMask64::default();
    for &p in &city.territory {
        let Some(kind) = board.resource(p) else {
            continue;
        };
        let resource = rules.resource(kind);
        if class.is_none_or(|k| resource.class == k)
            && !counted.contains(kind.index())
            && board.city_owner(p) == Some(city.id)
            && board.geometry().distance(city.plot, p) <= crate::economy::CITY_WORK_RADIUS
            && state.sees_resource(owner, resource)
            && board.improvement(p).is_some()
            && !board.is_improvement_pillaged(p)
        {
            counted.insert(kind.index());
        }
    }
    counted
}

pub(crate) fn coastal_wonders<'a>(
    state: &'a GameState,
    city: &'a c6_state::City,
) -> impl Iterator<Item = (usize, PlotId)> + 'a {
    city.wonder_districts
        .iter()
        .copied()
        .filter(|&(_, p)| on_or_adjacent_to_coast(state, p))
}

/// Sum scalar modifiers for `(target, channel)`.
#[inline]
pub fn sum_i32(
    rules: &CompiledRules,
    state: &GameState,
    target: TargetKind,
    channel: Channel,
    ctx: &EvalContext,
) -> i32 {
    let mut total = 0i32;
    for m in matching_modifiers(rules, state, target, channel, ctx) {
        match m.def.op {
            ModifierOp::HandicapScale { base, origin, step } => {
                if let Some(d) = state.players().get(ctx.player).and_then(|p| p.difficulty()) {
                    total += base + step * (d as i32 - origin as i32);
                }
            }
            ModifierOp::ResourceDiversity(class, amount) => {
                total += amount * improved_types(rules, state, ctx, Some(class)).count() as i32;
            }
            ModifierOp::PerCoastalWonder(amount) => {
                if let Some(city) = ctx.city.and_then(|cid| state.cities().get(cid)) {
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
                if let Some(c) = ctx.city.and_then(|id| state.cities().get(id)) {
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
                    .living_allies(ctx.player)
                    .map(|(id, _)| {
                        state
                            .diplomacy()
                            .get(ctx.player, id)
                            .alliance_level(state.game_speed())
                    })
                    .max()
                    .unwrap_or(0);
                total += pct * i32::from(strongest);
            }
            ModifierOp::PerTechCompletion(k, pct) => total += tech_completions(state, ctx, k) * pct,
            ModifierOp::ParkAmenities => {
                if let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) {
                    total += i32::from(city.park_amenities);
                }
            }
            ModifierOp::BankruptcyAmenities => {
                let loss = state
                    .players()
                    .get(ctx.player)
                    .map_or(0, |p| i32::from(p.bankruptcy_amenities));
                total = total.saturating_sub(loss);
            }
            // Resources::ChangeResourceStockpileCap scales each source separately.
            ModifierOp::Add(v) if channel == Channel::StockpileCapacity => {
                total = total.saturating_add(state.game_speed().adjust(v))
            }
            ModifierOp::Add(v) | ModifierOp::AddPercent(v) => total = total.saturating_add(v),
            _ => {}
        }
    }
    total
}

/// Sum flat `AddYields(y)` modifiers for `(target, channel)`.
#[inline]
pub fn sum_yields(
    rules: &CompiledRules,
    state: &GameState,
    target: TargetKind,
    channel: Channel,
    ctx: &EvalContext,
) -> Yields {
    YieldBatch::new(rules, state).sum(target, channel, ctx)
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
        c: &c6_state::City,
        order: Option<c6_state::ProductionItem>,
    ) -> (c6_core::Yields, c6_core::Yields) {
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

    pub fn sum(&mut self, target: TargetKind, channel: Channel, ctx: &EvalContext) -> Yields {
        self.sum_with_destination(target, channel, ctx, None)
    }

    pub(crate) fn sum_with_destination(
        &mut self,
        target: TargetKind,
        channel: Channel,
        ctx: &EvalContext,
        mut observed: Option<LocalResources>,
    ) -> Yields {
        let rules = self.rules;
        let state = self.state;
        let mut total = Yields::ZERO;
        for m in matching_modifiers(rules, state, target, channel, ctx) {
            match m.def.op {
                ModifierOp::AddYields(y) => total += y,
                ModifierOp::HandicapYields { origin, step } => {
                    if let Some(d) = state.players().get(ctx.player).and_then(|p| p.difficulty()) {
                        total += step.scale_percent((d as i32 - origin as i32 - 1) * 100);
                    }
                }
                ModifierOp::PerMajorTradingPartner(y) => {
                    if let Some(city) = ctx.city {
                        let mut partners = c6_core::BitMask64::default();
                        for (_, route) in state.trade_routes().iter() {
                            if route.origin == city
                                && let Some(dest) = state.cities().get(route.destination)
                                && dest.owner != ctx.player
                                && !partners.contains(dest.owner.index())
                                && state.players().get(dest.owner).is_some_and(|p| {
                                    p.alive && p.kind == c6_state::PlayerKind::Major
                                })
                            {
                                partners.insert(dest.owner.index());
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PerOriginFollower(y) => {
                    if let Some(origin) = ctx.city.and_then(|id| state.cities().get(id))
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
                    let city = if trade && matches!(m.def.op, ModifierOp::PerSpecialtyDistrict(_)) {
                        ctx.plot
                            .and_then(|plot| state.city_at_plot(plot))
                            .map(|(_, city)| city)
                    } else {
                        ctx.city.and_then(|id| state.cities().get(id))
                    };
                    if let Some(city) = city {
                        for &id in &city.districts {
                            if let Some(d) = state.districts().get(id)
                                && d.completed
                                && (trade || !d.pillaged)
                                && rules.district(d.kind).specialty
                            {
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PerReligion(metric, y) => {
                    let scale = self
                        .religion
                        .scale_percent(rules, state, ctx.player, metric);
                    total += y.scale_percent(scale - 100);
                }
                // Player::Trade compares distinct techs and civics against a
                // major partner. Partial groups round up independently.
                ModifierOp::TradeProgressDifference(n) => {
                    if let Some(origin) = state.players().get(ctx.player)
                        && let Some(other) = ctx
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
                    if observed.is_none()
                        && let Some((_, city)) = ctx.plot.and_then(|p| state.city_at_plot(p))
                    {
                        observed = Some(LocalResources::count(rules, state, city));
                    }
                    if let Some(counts) = observed {
                        for _ in 0..counts.get(class) {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerOriginResource(class, y)
                | ModifierOp::PerDestinationResource(class, y) => {
                    if let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) {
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
                        ctx.plot
                            .and_then(|p| state.city_at_plot(p))
                            .map(|(_, city)| city)
                    } else {
                        ctx.city.and_then(|id| state.cities().get(id))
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
                                .is_some_and(|(owner, _)| owner == ctx.player)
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
                    for _ in 0..improved_types(rules, state, ctx, class).count() {
                        total += y;
                    }
                }
                ModifierOp::PerCityTerrainPair(t, y) => {
                    // CalculateYieldPerTerrainType counts assigned plots, worked
                    // or idle, in the first three rings and floors the total.
                    if let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) {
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
                    if let Some(city) = ctx.city.and_then(|c| state.cities().get(c)) {
                        for &p in &city.territory {
                            if state.board().terrain(p) == t {
                                total += y;
                            }
                        }
                    }
                }
                ModifierOp::PoweredBuildingBonus(extra) => {
                    if let Some(city) = ctx.city.and_then(|c| state.cities().get(c)) {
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
                    if let Some(c) = ctx.city.and_then(|id| state.cities().get(id)) {
                        total +=
                            y.scale_percent((c.foreign_routes_passing_through as i32 - 1) * 100);
                    }
                }
                ModifierOp::PerPopulation(y) => {
                    if let Some(c) = ctx.city.and_then(|id| state.cities().get(id)) {
                        total += y.scale_percent((i32::from(c.population) - 1) * 100);
                    }
                }
                ModifierOp::PerEnvoy(y) => {
                    for (id, p) in state.players().iter() {
                        if p.alive && p.kind == PlayerKind::CityState {
                            let count = state.effective_envoys(ctx.player, id);
                            total += y.scale_percent((count - 1) * 100);
                        }
                    }
                }
                ModifierOp::PerSuzerainty(y) => {
                    for (id, p) in state.players().iter() {
                        if p.alive
                            && p.kind == PlayerKind::CityState
                            && state.suzerain(id) == Some(ctx.player)
                        {
                            total += y;
                        }
                    }
                }
                ModifierOp::PerAdjacentTerrainPair(t, y) => {
                    if let Some(plot) = ctx.plot {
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
                    if let Some(plot) = ctx
                        .plot
                        .or_else(|| ctx.city.and_then(|c| state.cities().get(c)).map(|c| c.plot))
                    {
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
                    if let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) {
                        total += crate::progression::works::owner_output(rules, state, city).0;
                    }
                }
                ModifierOp::PerWonder(y) => {
                    if let Some(c) = ctx.city.and_then(|id| state.cities().get(id)) {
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
        let (stock, _) = c6_rules::stock_rules();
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
        let mut log = c6_state::DeltaLog::new();
        let mut w = state.world_mut(&mut log);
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
                let mut ctx = EvalContext::for_unit(owner, uid, u.plot);
                ctx.friendly_territory = Some(i == 1);
                ctx.enemy_territory = Some(i == 2);
                let expected = rules
                    .modifiers
                    .slice(target, channel)
                    .iter()
                    .chain(rules.modifiers.traits(leader, target, channel))
                    .filter(|m| active(&rules, s, &ctx, m))
                    .fold(0i32, |v, m| match m.def.op {
                        ModifierOp::Add(n) => v.saturating_add(n),
                        _ => unreachable!(),
                    });
                assert_eq!(actual, expected, "row {i}, {promotion:?}");
            }
        }
    }
}
