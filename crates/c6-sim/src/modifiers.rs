//! Single unified modifier evaluator for c6-sim.
//! Evaluates `CompiledRules::modifiers` in O(bucket_size) with zero allocations.

mod conversions;
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId, Yields};
use c6_rules::{
    AttackMode, Channel, CompiledModifier, CompiledRules, ModifierOp, ModifierSource, Predicate,
    TargetKind, UnitClass,
};
use c6_state::{GameState, PlayerKind};

#[derive(Clone, Copy, Debug)]
pub struct EvalContext {
    pub player: PlayerId,
    pub city: Option<CityId>,
    pub unit: Option<UnitId>,
    pub plot: Option<PlotId>,
    /// Hypothetical turn start for movement planning, including remembered borders.
    pub friendly_territory: Option<bool>,
    /// Optional target unit class/era when evaluating production or combat.
    pub target_unit_kind: Option<c6_core::UnitKind>,
    pub combat: Option<CombatEvalFacts>,
    pub great_person: Option<c6_rules::GreatPersonClass>,
}

#[derive(Clone, Copy, Debug)]
pub struct CombatEvalFacts {
    pub attacking: bool,
    pub method: AttackMode,
    pub opponent_owner: Option<PlayerId>,
    pub opponent_class: Option<UnitClass>,
    pub opponent_domain: Option<c6_rules::Domain>,
    pub opponent_fortified: bool,
    pub opponent_is_barbarian: bool,
    pub opponent_is_wounded: bool,
    pub opponent_is_site: bool,
    pub defender_plot: PlotId,
}

impl EvalContext {
    pub fn for_player(player: PlayerId) -> Self {
        Self {
            player,
            city: None,
            unit: None,
            plot: None,
            friendly_territory: None,
            target_unit_kind: None,
            combat: None,
            great_person: None,
        }
    }

    pub fn for_city(player: PlayerId, city: CityId) -> Self {
        Self {
            player,
            city: Some(city),
            unit: None,
            plot: None,
            friendly_territory: None,
            target_unit_kind: None,
            combat: None,
            great_person: None,
        }
    }

    pub fn for_unit(player: PlayerId, unit: UnitId, plot: PlotId) -> Self {
        Self {
            player,
            city: None,
            unit: Some(unit),
            plot: Some(plot),
            friendly_territory: None,
            target_unit_kind: None,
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
            .wonder_city(kind)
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

fn predicate_matches(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    pred: &Predicate,
) -> bool {
    match pred {
        Predicate::Always => true,
        Predicate::InWonderCity(k) => state.wonder_city(*k).is_some_and(|city| {
            ctx.city
                .or_else(|| ctx.plot.and_then(|p| state.board().city_owner(p)))
                == Some(city)
        }),
        Predicate::NearWonder(k, range) => state
            .wonder_city(*k)
            .and_then(|city| state.cities().get(city))
            .zip(ctx.city.and_then(|id| state.cities().get(id)))
            .is_some_and(|(host, c)| {
                host.territory.iter().any(|&p| {
                    state.board().wonder(p) == Some(*k)
                        && state.board().geometry().distance(p, c.plot) <= *range
                })
            }),
        Predicate::Not(p) => !predicate_matches(rules, state, ctx, p),
        Predicate::AppealAtLeast(n) => ctx
            .plot
            .is_some_and(|p| crate::progression::parks::appeal(rules, state, p) >= *n),
        Predicate::ReligiousUnit => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| rules.unit(u.kind).religious_strength > 0),
        Predicate::NearHolySite(radius) => ctx.plot.is_some_and(|plot| {
            state
                .board()
                .geometry()
                .in_radius(plot, *radius)
                .filter_map(|(p, _)| {
                    state
                        .board()
                        .district(p)
                        .and_then(|id| state.districts().get(id))
                })
                .any(|d| {
                    d.completed
                        && !d.pillaged
                        && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                })
        }),
        Predicate::HasWorshipBuilding => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.buildings
                    .iter_ones()
                    .any(|i| rules.buildings[i].worship && !c.pillaged_buildings.contains(i))
            }),
        Predicate::FoundedByAnotherPlayer => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.original_owner != c.owner),
        Predicate::FoundedCoastalHomeContinent => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.owner == c.original_owner
                    && state.board().is_coastal_land(c.plot)
                    && state.players().get(c.owner).is_some_and(|p| {
                        p.home_continent.or_else(|| {
                            state
                                .cities()
                                .get(p.original_capital)
                                .map(|home| state.board().continent(home.plot))
                        }) == Some(state.board().continent(c.plot))
                    })
            }),
        Predicate::HomeContinent => state
            .players()
            .get(ctx.player)
            .and_then(|p| state.cities().get(p.capital))
            .zip(ctx.combat.map(|f| f.defender_plot).or(ctx.plot))
            .is_some_and(|(c, p)| state.board().continent(p) == state.board().continent(c.plot)),
        Predicate::AlliedRoute | Predicate::SuzerainRoute | Predicate::CityStateRoute => ctx
            .plot
            .and_then(|p| state.board().owner(p))
            .is_some_and(|other| {
                other != ctx.player
                    && match pred {
                        Predicate::AlliedRoute => state.diplomacy().get(ctx.player, other).alliance,
                        Predicate::SuzerainRoute => {
                            state.suzerain(other) == Some(ctx.player)
                                || state.suzerain(ctx.player) == Some(other)
                        }
                        _ => state
                            .players()
                            .get(other)
                            .is_some_and(|p| p.kind == PlayerKind::CityState),
                    }
            }),
        Predicate::DominantOverPlotOwner => ctx
            .plot
            .and_then(|plot| state.board().owner(plot))
            .zip(state.players().get(ctx.player))
            .is_some_and(|(target, p)| {
                target != ctx.player && p.tourism.dominant_over.contains(target.index())
            }),
        Predicate::InternationalRoute => ctx
            .plot
            .and_then(|p| state.board().owner(p))
            .is_some_and(|other| other != ctx.player),
        Predicate::CityOnCoast => ctx
            .city
            .and_then(|c| state.cities().get(c))
            .is_some_and(|c| state.board().is_coastal_land(c.plot)),
        Predicate::NearCoast => ctx.plot.is_some_and(|p| {
            state.board().is_coastal_land(p) || state.board().terrain(p) == c6_rules::Terrain::Coast
        }),
        Predicate::OnRiver => ctx.plot.is_some_and(|p| state.board().has_any_river(p)),
        Predicate::Levied => ctx.unit.is_some_and(|id| state.diplomacy().is_levied(id)),
        Predicate::OpponentAge(age) => ctx
            .combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.ages.age == *age),
        Predicate::OpponentMinor => ctx
            .combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.kind == PlayerKind::CityState),
        Predicate::DifferentReligion => ctx
            .combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| {
                p.religion.is_some()
                    && p.religion != state.players().get(ctx.player).and_then(|p| p.religion)
            }),
        Predicate::HasNotImproved => ctx
            .plot
            .is_some_and(|p| state.board().improvement(p).is_none()),
        Predicate::HappyCity => ctx
            .city
            .is_some_and(|id| crate::economy::city_net_amenities(rules, state, id) >= 3),
        Predicate::UnitType(k) => {
            ctx.target_unit_kind.or_else(|| {
                ctx.unit
                    .and_then(|id| state.units().get(id))
                    .map(|u| u.kind)
            }) == Some(*k)
        }
        Predicate::GpClass(k) => ctx.great_person == Some(*k),
        Predicate::MilitaryAdvisory(support) => state.congress().resolutions.iter().any(|r| {
            r.support == *support
                && matches!(r.target,c6_state::congress::Target::Units(class)
                if ctx.target_unit_kind.is_some_and(|k| rules.unit(k).class == class))
        }),
        Predicate::Patronage(support) => state.congress().resolutions.iter().any(|r| {
            r.support == *support
                && matches!(r.target,c6_state::congress::Target::GreatPeople(class)
                if ctx.great_person == Some(class))
        }),
        Predicate::Alliance(kind) => ctx
            .plot
            .and_then(|plot| state.board().owner(plot))
            .is_some_and(|other| {
                state.diplomacy().get(ctx.player, other).alliance_kind == Some(*kind)
            }),
        Predicate::CommonMilitaryEnemy => {
            ctx.combat
                .and_then(|c| c.opponent_owner)
                .is_some_and(|enemy| {
                    state.is_at_war(ctx.player, enemy)
                        && state.diplomacy().allies(ctx.player).any(|(other, kind)| {
                            kind == c6_rules::Alliance::Military && state.is_at_war(other, enemy)
                        })
                })
        }
        Predicate::Age(age) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.ages.age == *age),
        Predicate::GoldenDedication(d) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.ages.age.is_golden() && p.ages.dedications.contains(*d as usize)),
        Predicate::Builder | Predicate::Settler => ctx
            .target_unit_kind
            .or_else(|| {
                ctx.unit
                    .and_then(|id| state.units().get(id))
                    .map(|u| u.kind)
            })
            .is_some_and(|kind| {
                let flags = rules.unit(kind).flags;
                if matches!(pred, Predicate::Builder) {
                    flags.can_improve
                } else {
                    flags.can_found_city
                }
            }),
        Predicate::FriendlyTerritory => ctx.friendly_territory.unwrap_or_else(|| {
            ctx.plot
                .is_some_and(|p| state.board().owner(p) == Some(ctx.player))
        }),
        Predicate::HasGovernor => ctx
            .city
            .is_some_and(|cid| crate::diplomacy::loyalty::city_has_governor(state, cid)),
        Predicate::SpecialtyDistricts(n) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .filter(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
                    .take(*n as usize)
                    .count()
                    == *n as usize
            }),
        Predicate::ProducingWalls
        | Predicate::WonderEraAtMost(_)
        | Predicate::ProducingDistrict(_)
        | Predicate::ProducingNearRiver
        | Predicate::WonderEraBetween(_, _) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .and_then(|c| c.active_order())
            .and_then(|order| match order.item {
                // Repairs use the same building and zoning multipliers.
                c6_state::ProductionItem::RepairDistrict(id) => {
                    state
                        .districts()
                        .get(id)
                        .map(|d| c6_state::ProductionItem::District {
                            kind: d.kind,
                            plot: d.plot,
                        })
                }
                c6_state::ProductionItem::RepairBuilding(kind) => {
                    Some(c6_state::ProductionItem::Building(kind))
                }
                item => Some(item),
            })
            .is_some_and(|item| match (pred, item) {
                (
                    Predicate::ProducingDistrict(role),
                    c6_state::ProductionItem::District { kind, .. },
                ) => rules.district(kind).role == *role,
                (
                    Predicate::ProducingNearRiver,
                    c6_state::ProductionItem::District { plot, .. }
                    | c6_state::ProductionItem::Wonder { plot, .. },
                ) => state.board().has_any_river(plot),
                (
                    Predicate::WonderEraBetween(a, b),
                    c6_state::ProductionItem::Wonder { kind, .. },
                ) => (*a..=*b).contains(&rules.wonder(kind).era),
                (Predicate::ProducingWalls, c6_state::ProductionItem::Building(k)) => {
                    rules.building(k).outer_defense_hp > 0
                }
                (
                    Predicate::WonderEraAtMost(era),
                    c6_state::ProductionItem::Wonder { kind, .. },
                ) => rules.wonder(kind).era <= *era,
                _ => false,
            }),
        Predicate::SpreadsReligion => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| rules.unit(u.kind).flags.can_spread_religion),
        Predicate::CityPowered => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.power_demand > 0 && c.power_supplied >= c.power_demand),
        Predicate::Formation(rank) => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| u.formation == *rank),
        Predicate::Improvement(kind) => ctx.plot.is_some_and(|plot| {
            state.board().improvement(plot) == Some(*kind)
                && !state.board().is_improvement_pillaged(plot)
        }),
        Predicate::PlotResource(kind) => {
            ctx.plot.and_then(|p| state.board().resource(p)) == Some(*kind)
        }
        Predicate::ImprovedResource(class) => ctx.plot.is_some_and(|plot| {
            let b = state.board();
            b.improvement(plot).is_some()
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot).is_some_and(|id| {
                    let res = rules.resource(id);
                    res.class == *class
                        && res.reveal_tech.is_none_or(|t| {
                            state
                                .players()
                                .get(ctx.player)
                                .is_some_and(|p| p.has_tech(t))
                        })
                })
        }),
        Predicate::MilitaryUnit => ctx
            .target_unit_kind
            .is_some_and(|k| rules.unit(k).is_combat()),
        Predicate::NoSpecialtyDistrict => {
            !predicate_matches(rules, state, ctx, &Predicate::SpecialtyDistricts(1))
        }
        Predicate::RiverHolySite => {
            ctx.city
                .and_then(|id| state.cities().get(id))
                .is_some_and(|c| {
                    c.districts
                        .iter()
                        .filter_map(|&id| state.districts().get(id))
                        .any(|d| {
                            d.completed
                                && !d.pillaged
                                && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                                && state.board().has_any_river(d.plot)
                        })
                })
        }
        Predicate::DistrictRole(role) => ctx
            .plot
            .and_then(|p| state.board().district(p))
            .and_then(|id| state.districts().get(id))
            .is_some_and(|d| rules.district(d.kind).role == *role),
        Predicate::FollowsFoundedReligion | Predicate::ForeignCityFollowingReligion => ctx
            .combat
            .and_then(|c| state.board().city_owner(c.defender_plot))
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                (c.owner == ctx.player) == matches!(pred, Predicate::FollowsFoundedReligion)
                    && c.majority_religion().is_some_and(|rid| {
                        state
                            .players()
                            .get(ctx.player)
                            .is_some_and(|p| p.religion == Some(rid))
                    })
            }),
        Predicate::ResourceShortage => {
            ctx.unit
                .and_then(|id| state.units().get(id))
                .is_some_and(|u| {
                    let def = rules.unit(u.kind);
                    def.resource_upkeep > 0
                        && def.prereq_resource.is_some_and(|res| {
                            state
                                .players()
                                .get(u.owner)
                                .is_some_and(|p| p.shortages.contains(res.index()))
                        })
                })
        }
        Predicate::CityLoyalty { min, max } => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| (*min..=*max).contains(&c.loyalty)),
        Predicate::HasCapital => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.capital.is_some()),
        Predicate::IsCapital => ctx.city.is_some_and(|cid| {
            state
                .players()
                .get(ctx.player)
                .is_some_and(|p| p.capital == cid)
        }),
        Predicate::AtWar => !state.diplomacy().war_mask(ctx.player).is_empty(),
        Predicate::HasDistrict(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| {
                c.districts.iter().any(|&did| {
                    state.districts().get(did).is_some_and(|d| {
                        (d.kind == *kind
                            || rules
                                .leader(state.players().get(ctx.player).and_then(|p| p.leader))
                                .is_some_and(|l| l.district(*kind) == d.kind))
                            && d.completed
                            && !d.pillaged
                    })
                })
            }),
        Predicate::HasBuilding(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| {
                c.has_operating_building(*kind)
                    || rules
                        .leader(state.players().get(ctx.player).and_then(|p| p.leader))
                        .is_some_and(|l| c.has_operating_building(l.building(*kind)))
            }),
        Predicate::HasTech(tech) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.has_tech(*tech)),
        Predicate::HasCivic(civic) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.has_civic(*civic)),
        Predicate::Terrain(t) => ctx.plot.is_some_and(|p| state.board().terrain(p) == *t),
        Predicate::Feature(f) => ctx.plot.is_some_and(|p| state.board().feature(p) == *f),
        Predicate::Hills => ctx.plot.is_some_and(|p| state.board().is_hills(p)),
        Predicate::UnitDomain(dom) => {
            let kind = ctx
                .target_unit_kind
                .or_else(|| ctx.unit.and_then(|u| state.units().get(u)).map(|u| u.kind));
            kind.is_some_and(|k| rules.unit(k).domain == *dom)
        }
        Predicate::UnitClass(cls) => {
            let kind = ctx
                .target_unit_kind
                .or_else(|| ctx.unit.and_then(|u| state.units().get(u)).map(|u| u.kind));
            kind.is_some_and(|k| rules.unit(k).class == *cls)
        }
        Predicate::UnitEraAtMost(era) => {
            let kind = ctx
                .target_unit_kind
                .or_else(|| ctx.unit.and_then(|u| state.units().get(u)).map(|u| u.kind));
            kind.is_some_and(|k| rules.unit(k).era <= *era)
        }
        Predicate::CombatAttacking => ctx.combat.is_some_and(|c| c.attacking),
        Predicate::CombatDefending => ctx.combat.is_some_and(|c| !c.attacking),
        Predicate::CombatMethod(m) => ctx.combat.is_some_and(|c| c.method == *m),
        Predicate::CombatVsUnitClass(cls) => {
            ctx.combat.is_some_and(|c| c.opponent_class == Some(*cls))
        }
        Predicate::CombatVsCityOrDistrict => ctx.combat.is_some_and(|c| c.opponent_is_site),
        Predicate::CombatVsDomain(d) => ctx.combat.is_some_and(|c| c.opponent_domain == Some(*d)),
        Predicate::CombatVsFortified => ctx.combat.is_some_and(|c| c.opponent_fortified),
        Predicate::CombatVsWounded => ctx.combat.is_some_and(|c| c.opponent_is_wounded),
        Predicate::CombatOnRoughTerrain => ctx.combat.is_some_and(|c| {
            let b = state.board();
            b.is_hills(c.defender_plot)
                || matches!(
                    b.feature(c.defender_plot),
                    c6_rules::Feature::Woods | c6_rules::Feature::Rainforest
                )
        }),
        Predicate::CombatOnDistrictOrCity => ctx.plot.is_some_and(|p| {
            state.board().district(p).is_some() || state.city_at_plot(p).is_some()
        }),
        Predicate::CombatVsBarbarian => ctx.combat.is_some_and(|c| c.opponent_is_barbarian),
        Predicate::All(list) => list.iter().all(|p| predicate_matches(rules, state, ctx, p)),
        Predicate::Any(list) => list.iter().any(|p| predicate_matches(rules, state, ctx, p)),
    }
}

#[inline]
fn matching_modifiers<'r>(
    rules: &'r CompiledRules,
    state: &'r GameState,
    target: TargetKind,
    channel: Channel,
    ctx: &'r EvalContext,
) -> impl Iterator<Item = &'r CompiledModifier> + 'r {
    rules
        .modifiers
        .slice(target, channel)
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
    source_is_active(state, ctx, m.source) && predicate_matches(rules, state, ctx, &m.def.predicate)
}

#[inline]
pub fn unit_bonus(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    channel: Channel,
) -> i32 {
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
        return 0;
    }
    sum_i32(
        rules,
        state,
        TargetKind::Unit,
        channel,
        &EvalContext::for_unit(u.owner, u.id, u.plot),
    )
}

#[inline]
pub fn has_ability(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
    flag: c6_rules::RuleFlag,
) -> bool {
    let leader = state.players().get(u.owner).and_then(|p| p.leader);
    if !rules.modifiers.may_grant_flag(leader, flag, &u.promotions) {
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
            ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
            _ => 0,
        })
        .sum()
}

/// Sum scalar `Add(v)` / `AddPercent(v)` modifiers for `(target, channel)`.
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
            ModifierOp::ImprovementAmenities(k, radius, types) => {
                let Some(center) = state
                    .wonder_city(k)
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
            ModifierOp::ParkAmenities => {
                if let Some(city) = ctx.city {
                    total += crate::progression::parks::amenities(state, city);
                }
            }
            ModifierOp::BankruptcyAmenities => {
                let loss = state
                    .players()
                    .get(ctx.player)
                    .map_or(0, |p| i32::from(p.bankruptcy_amenities));
                total = total.saturating_sub(loss);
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
}

impl<'a> YieldBatch<'a> {
    pub fn new(rules: &'a CompiledRules, state: &'a GameState) -> Self {
        Self {
            rules,
            state,
            religion: Default::default(),
        }
    }

    pub fn snapshot(&self) -> (&'a CompiledRules, &'a GameState) {
        (self.rules, self.state)
    }

    pub fn sum(&mut self, target: TargetKind, channel: Channel, ctx: &EvalContext) -> Yields {
        let rules = self.rules;
        let state = self.state;
        let mut total = Yields::ZERO;
        for m in matching_modifiers(rules, state, target, channel, ctx) {
            match m.def.op {
                ModifierOp::AddYields(y) => total += y,
                ModifierOp::PerReligion(metric, y) => {
                    let count = self.religion.count(rules, state, ctx.player, metric);
                    total += y.scale_percent((count - 1).saturating_mul(100));
                }
                ModifierOp::PerDestinationImprovement(_, y)
                | ModifierOp::PerDestinationResource(_, y) => {
                    let destination = if channel == Channel::TradeSent {
                        ctx.plot
                            .and_then(|p| state.city_at_plot(p))
                            .map(|(_, city)| city)
                    } else {
                        ctx.city.and_then(|id| state.cities().get(id))
                    };
                    if let Some(city) = destination {
                        let board = state.board();
                        for &p in &city.territory {
                            if board.city_owner(p) != Some(city.id)
                                || board.geometry().distance(city.plot, p) > 3
                            {
                                continue;
                            }
                            let applies = match m.def.op {
                                ModifierOp::PerDestinationImprovement(kind, _) => {
                                    board.improvement(p) == Some(kind)
                                }
                                ModifierOp::PerDestinationResource(class, _) => {
                                    board.resource(p).is_some_and(|k| {
                                        let res = rules.resource(k);
                                        res.class == class
                                            && res.reveal_tech.is_none_or(|tech| {
                                                state
                                                    .players()
                                                    .get(city.owner)
                                                    .is_some_and(|owner| owner.has_tech(tech))
                                            })
                                    })
                                }
                                _ => unreachable!(),
                            };
                            if applies {
                                total += y;
                            }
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
                            if state.board().wonder(plot).is_some() {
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
