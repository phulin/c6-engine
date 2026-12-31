use super::*;
use c6_core::UnitKind;
use c6_rules::AbilityTags as Tags;

/// The two enemy penalties attach to the recipient. Tagma grants an ability
/// to its own army, then checks for a friendly Tagma at the battle itself.
fn nearby_strength(
    state: &GameState,
    unit: &Unit,
    at: PlotId,
    battle: PlotId,
    viewer: Option<&crate::state::Player>,
) -> i32 {
    let geo = state.board().geometry();
    let visible = |u: &Unit| {
        viewer.is_none_or(|p| p.id == u.owner || crate::visibility::sees_unit(state, p, u))
    };
    let mut varu = false;
    let mut toa = false;
    for u in geo
        .neighborhood(at, 1)
        .skip(1)
        .flat_map(|p| state.units_at(p))
        .filter_map(|id| state.units().get(id))
    {
        if matches!(u.kind, UnitKind::IndianVaru | UnitKind::MaoriToa)
            && state.is_at_war(unit.owner, u.owner)
            && visible(u)
        {
            varu |= u.kind == UnitKind::IndianVaru;
            toa |= u.kind == UnitKind::MaoriToa;
        }
    }
    let penalty = -5 * (i32::from(varu) + i32::from(toa));
    let def = state.rules().unit(unit.kind);
    let religious = def.flags.ability_tags.matches(Tags::RELIGIOUS_ALL);
    if !religious && !(def.is_combat() && def.domain == Domain::Land) {
        return penalty;
    }
    for other in geo
        .neighborhood(battle, 1)
        .skip(usize::from(!religious))
        .flat_map(|p| state.units_at(p))
        .filter_map(|id| state.units().get(id))
        .filter(|u| u.kind == UnitKind::ByzantineTagma && visible(u))
    {
        if other.owner == unit.owner && (religious || geo.distance(at, other.plot) <= 2) {
            return penalty + 4;
        }
        if (state.suzerain(other.owner) == Some(unit.owner)
            || state
                .living_allies(unit.owner)
                .any(|(id, _)| id == other.owner))
            && state.players().get(unit.owner).is_some_and(|p| {
                p.units
                    .iter()
                    .filter_map(|&id| state.units().get(id))
                    .any(|u| {
                        u.kind == UnitKind::ByzantineTagma
                            && (religious || geo.distance(at, u.plot) <= 2)
                    })
            })
        {
            return penalty + 4;
        }
    }
    penalty
}

pub(super) fn adjacency_q8(state: &GameState, unit: &Unit, allies: i32, attacking: bool) -> i32 {
    if allies == 0 {
        return 0;
    }
    let channel = if attacking {
        Channel::FlankingPercent
    } else {
        Channel::SupportPercent
    };
    let percent = modifiers::unit_bonus(state, unit, channel);
    allies * 2 * (256 + percent * 256 / 100)
}

/// Count friendly adjacent combat units for Flanking/Support using `SimRuntime::units_at` (O(1) spatial!).
fn count_adjacent_allies(
    world: crate::World<'_>,
    owner: PlayerId,
    exclude: UnitId,
    around: PlotId,
    flanking: bool,
    observer: Option<PlayerId>,
) -> i32 {
    let rules = world.rules();
    let state = world.state;
    let mut count = 0i32;
    for n in state.board().geometry().neighbors_raw(around) {
        let Some(n) = n.into_option() else { continue };
        for uid in world.state.units_at(n) {
            if uid == exclude {
                continue;
            }
            let Some(other) = state.units().get(uid) else {
                continue;
            };
            // A projected defender brings its linked combat escort
            // onto its own hex. A ship left offshore stays adjacent.
            if !flanking
                && let Some(viewer) = observer
                && other.escort.is_some()
                && state
                    .units()
                    .get(exclude)
                    .is_some_and(|d| d.plot != around && d.escort == other.escort)
                && (rules.unit(other.kind).domain != Domain::Sea
                    || !crate::movement::projected_mooring(state, viewer, around))
            {
                continue;
            }
            if other.owner != owner
                || other.hp <= 0
                || observer
                    .and_then(|id| state.players().get(id))
                    .is_some_and(|p| {
                        p.id != other.owner && !crate::visibility::sees_unit(state, p, other)
                    })
            {
                continue;
            }
            let def = rules.unit(other.kind);
            if !def.is_combat() || (flanking && def.domain == Domain::Air) {
                continue;
            }
            if flanking && other.embarked {
                continue;
            }
            count += 1;
        }
    }
    count
}

/// Terrain, feature, improvement, and fortification defense bonus on `plot`.
pub fn terrain_defense_bonus(state: &GameState, plot: PlotId) -> i32 {
    defense_at(state, plot, None)
}

fn defense_at(state: &GameState, plot: PlotId, observer: Option<PlayerId>) -> i32 {
    let b = state.board();
    let memory = observer
        .and_then(|id| state.players().get(id))
        .filter(|p| !p.visible.contains(plot.index()))
        .map(|p| p.remembered[plot.index()]);
    let mut bonus = 0;
    if memory.map_or_else(|| b.is_hills(plot), |m| m.hills) {
        bonus += 3;
    }
    bonus += memory
        .map_or_else(|| b.feature(plot), |m| m.feature)
        .defense_modifier();
    if let Some(site) = b.landmark(plot) {
        bonus += i32::from(site.defense);
    }
    bonus + crate::movement::placement::defenses(state, plot, memory).0
}

/// Single authoritative combat strength evaluator for a unit (used by BOTH forecast and resolution).
pub fn evaluate_unit_strength(
    world: crate::World<'_>,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
) -> i32 {
    (unit_strength_q8(
        world,
        unit_id,
        attacking,
        method,
        opponent,
        attacker_plot,
        defender_plot,
        StrengthRole::Primary,
    ) + 128)
        >> 8
}

/// CLASS_ALL_ERAS on a unit without a prerequisite uses its owner's era.
pub(crate) fn unit_era(s: &GameState, owner: PlayerId, def: &c6_rules::UnitDef) -> c6_rules::Era {
    if def.promotion_class == UnitClass::Nihang {
        s.players().get(owner).map_or(def.era, |p| p.era)
    } else {
        def.era
    }
}

/// Each operating building can grant the ability to every Nihang owned by
/// the player. Multiple sources of the same ability only count once.
pub(crate) fn melee_base_bonus(
    state: &GameState,
    owner: PlayerId,
    unit: &c6_rules::UnitDef,
) -> i32 {
    let rules = state.rules();
    if unit.promotion_class != UnitClass::Nihang {
        return 0;
    }
    let mut tiers = 0u8;
    let Some(p) = state.players().get(owner) else {
        return 0;
    };
    for city in p.cities.iter().filter_map(|&id| state.cities().get(id)) {
        for index in city.buildings.iter_ones() {
            let b = &rules.buildings[index];
            if city.has_operating_building(b.kind)
                && let Some(tier) = b.encampment_building
                && tier != c6_rules::EncampmentBuilding::Stable
            {
                tiers |= 1 << tier as u8;
            }
        }
    }
    15 * tiers.count_ones() as i32
}

pub(super) fn embarked_strength(state: &GameState, unit: &Unit) -> i32 {
    let era = state
        .players()
        .get(unit.owner)
        .map_or(state.world_era(), |p| p.era);
    [10, 15, 15, 30, 35, 50, 55, 55, 55][era as usize]
}

pub(super) fn damage_fraction_q8(damage: i32) -> i32 {
    (damage as f32 * 0.01 * 256.0) as i32
}

pub(super) fn wound_q8(state: &GameState, u: &Unit, damage: i32) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let discount = modifiers::unit_bonus(state, u, Channel::WoundPenaltyDiscount);
    damage_fraction_q8(damage) * 10 * (256 - damage_fraction_q8(discount)) / 256
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StrengthRole {
    Projected(PlayerId),
    Primary,
    SupportComparison,
    AgainstBattery,
    MissileDefense,
}

impl StrengthRole {
    pub(super) fn defender_embarked(self, s: &GameState, u: &Unit, plot: PlotId) -> bool {
        match self {
            Self::Projected(viewer) => crate::movement::projected_embarked(s, viewer, u, plot),
            _ => u.embarked,
        }
    }
}

// Player effects enter the proposed combat exactly once per side.
// They do not affect the underlying district or garrison rating.
pub(super) fn player_strength(
    s: &GameState,
    owner: c6_core::PlayerId,
    opposing_unit: Option<&Unit>,
) -> i32 {
    // The Military Alliance effect adjusts the player's proposed strength.
    // Its versus-type requirement accepts only unit-on-unit proposals,
    // including religious combat, and excludes both locations and districts.
    let mut ctx = Evaluation::for_player(s, owner);
    ctx.foreign_player = opposing_unit.and_then(|u| s.players().get(u.owner));
    ctx.sum_i32(TargetKind::Player, Channel::CombatStrength)
}

// A support comparison has no target plot in XP2. Positional support and
// local city air defense only enter the subsequent damage calculation.
pub(super) fn unit_strength_q8(
    world: crate::World<'_>,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
    role: StrengthRole,
) -> i32 {
    observed_strength_q8(
        world,
        unit_id,
        attacking,
        method,
        opponent,
        attacker_plot,
        defender_plot,
        role,
        None,
    )
}

/// A supporting aircraft or battery defends the target plot from its
/// actual position. Only the projected primary defender changes plots.
pub(super) fn observed_strength_q8(
    world: crate::World<'_>,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
    role: StrengthRole,
    projection: Option<air::Projection>,
) -> i32 {
    let rules = world.rules();
    let state = world.state;
    let Some(unit) = state.units().get(unit_id) else {
        return 0;
    };
    let def = rules.unit(unit.kind);

    let embarked = if attacking {
        unit.embarked
    } else {
        role.defender_embarked(state, unit, defender_plot)
    };
    let (role, observer) = match role {
        StrengthRole::Projected(id) => (StrengthRole::Primary, Some(id)),
        other => (other, projection.map(|p| p.viewer)),
    };

    let (opp_unit, opp_owner, opp_is_site) = match opponent {
        Some(CombatTarget::Unit(oid)) => {
            let ou = state.units().get(oid);
            (ou, ou.map(|u| u.owner), false)
        }
        Some(CombatTarget::City(cid)) => (None, state.cities().get(cid).map(|c| c.owner), true),
        Some(CombatTarget::District(id)) => (
            None,
            state
                .districts()
                .get(id)
                .and_then(|d| state.board().owner(d.plot)),
            true,
        ),
        Some(CombatTarget::Location(plot)) => (None, state.board().owner(plot), false),
        None => (None, None, false),
    };
    let vs_air = opp_unit.is_some_and(|o| rules.unit(o.kind).domain == Domain::Air);
    let anti_air = !attacking
        && def.anti_air > 0
        && (vs_air
            || matches!(
                role,
                StrengthRole::MissileDefense | StrengthRole::SupportComparison
            ));
    // Only a unit attack uses the air support branch. A wall battery
    // compares the aircraft's melee rating with ordinary plot defenses.
    let air_defense =
        !attacking && !opp_is_site && (def.domain == Domain::Air || (anti_air && vs_air));
    let intelligence = if air_defense {
        0
    } else {
        opp_owner.map_or(0, |target| {
            crate::diplomacy::intelligence::combat_bonus(state, unit.owner, target)
        })
    };

    let cards = state
        .players()
        .get(unit.owner)
        .filter(|p| {
            def.flags
                .ability_tags
                .matches(Tags::ALPINE.or(Tags::ADMIRAL).or(Tags::AIRCRAFT))
                && p.leader == Some(c6_rules::Leader::Gorgo)
        })
        .map_or(0, |p| {
            p.active_policies
                .iter()
                .filter(|&&k| rules.policy(k).slot == c6_rules::PolicySlotKind::Military)
                .count() as i32
        });
    let holy_cities = if let Some(player) = state.players().get(unit.owner)
        && player.leader == Some(c6_rules::Leader::BasilII)
        && def
            .flags
            .ability_tags
            .matches(Tags::BYZANTINE_COMBAT.or(Tags::RELIGIOUS_ALL))
        && let Some(faith) = player.religion
    {
        state
            .religions()
            .iter()
            .filter_map(|(_, r)| state.cities().get(r.holy_city))
            .filter(|c| c.majority_religion() == Some(faith))
            .count() as i32
    } else {
        0
    };
    let viewer = observer.and_then(|id| state.players().get(id));
    let projected = |u: &Unit| {
        observer.is_some()
            && projection.is_none_or(|p| p.primary == u.id || p.follows(state, u, defender_plot))
    };
    let unit_plot = if !attacking && projected(unit) {
        defender_plot
    } else {
        unit.plot
    };
    let player_bonus = cards
        + nearby_strength(state, unit, unit_plot, defender_plot, viewer)
        + 3 * holy_cities
        + intelligence
        + player_strength(state, unit.owner, opp_unit)
        + opp_owner.map_or(0, |id| {
            state
                .congress()
                .emergency_strength(unit.owner, id, opp_unit.is_some())
        });
    if method == AttackMode::Theological {
        let alliance = state
            .ally_at_level(unit.owner, c6_rules::Alliance::Religious, 2)
            .zip(opp_unit)
            .is_some_and(|(ally, other)| {
                other.owner != ally
                    && [unit.owner, ally].into_iter().all(|id| {
                        state
                            .players()
                            .get(id)
                            .is_some_and(|p| p.religion != other.religion)
                    })
            });
        return theology::strength_q8(
            world,
            unit,
            attacker_plot,
            defender_plot,
            attacking,
            observer,
            opp_owner,
        ) + 256 * (player_bonus + 10 * i32::from(alliance))
            - wound_q8(state, unit, i32::from(Unit::MAX_HP - unit.hp));
    }

    // 1. Base strength for this role.
    // XP2 ignores embarked strength only when landing on coastal land.
    // A lake shore qualifies for neither that exception nor the penalty.
    let amphibious = attacking
        && method == AttackMode::Melee
        && embarked
        && state.board().is_coastal_land(defender_plot);
    let use_embarked = embarked
        && !def.flags.fights_embarked
        && !matches!(
            def.formation,
            c6_rules::FormationClass::Support | c6_rules::FormationClass::Civilian
        );
    let base = if attacking {
        match method {
            AttackMode::Melee if use_embarked && !amphibious => embarked_strength(state, unit),
            AttackMode::Melee => def.melee as i32,
            AttackMode::Ranged if role == StrengthRole::AgainstBattery => def.melee as i32,
            AttackMode::Ranged => def.ranged as i32,
            AttackMode::Bombard => def.bombard as i32,
            AttackMode::Theological => unreachable!(),
        }
    } else if anti_air {
        air::anti_air_strength(state, unit)
    } else if use_embarked {
        embarked_strength(state, unit)
    } else {
        def.melee as i32
    };
    let base = if !anti_air && (!attacking || method == AttackMode::Melee) {
        base + melee_base_bonus(state, unit.owner, def)
    } else {
        base
    };
    if base <= 0 {
        return 0;
    }

    let base = if anti_air {
        base
    } else {
        let channel = if attacking && method == AttackMode::Bombard {
            Channel::BombardFormationStrength
        } else {
            Channel::FormationStrength
        };
        base + modifiers::unit_bonus(state, unit, channel)
    };

    // The district overload of GetDefenseStrengthModifier returns after
    // wounds and fuel for vulnerable transports. GetCombat(false) already
    // includes their formation, but proposals (including drones) never apply.
    let fuel = if state
        .players()
        .get(unit.owner)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
    {
        unit.fuel_penalty.max(0)
    } else {
        0
    };
    let wounds = wound_q8(state, unit, i32::from(Unit::MAX_HP - unit.hp));
    if !attacking && opp_is_site && embarked && !def.flags.fights_embarked {
        return (base - fuel) * 256 - wounds;
    }
    let mut total = base + player_bonus - fuel;
    // Both unit and district overloads use the working city of the
    // defense plot. The governor belongs to that city, even when a
    // friendly foreign unit is defending its territory.
    if !air_defense
        && opponent.is_some()
        && def.religious_strength == 0
        && let Some(city) = state.board().city_owner(defender_plot)
        && let Some(owner) = state.cities().get(city).map(|c| c.owner)
        && state.players().get(owner).is_some_and(|p| {
            p.has_established_promotion(city, c6_rules::GovernorPromotion::GarrisonCommander)
                || p.has_established_promotion(city, c6_rules::GovernorPromotion::HeadFalconer)
        })
        && (owner == unit.owner
            || crate::diplomacy::war::teams_friendly(state, owner, unit.owner)
            || state.suzerain(owner) == Some(unit.owner))
    {
        total += 5;
    }
    if attacking
        && (def
            .flags
            .ability_tags
            .matches(Tags::LAND_TRAINING.or(Tags::ADMIRAL).or(Tags::AIRCRAFT)))
    {
        let per_luxury = modifiers::unit_bonus(state, unit, Channel::OwnedLuxuryAttack);
        if per_luxury > 0
            && let Some(p) = state.players().get(unit.owner)
        {
            let owned = crate::economy::luxuries::inventory(state, p)
                .into_iter()
                .filter(|s| s.available() > 0)
                .count();
            total += per_luxury * owned as i32;
        }
    }
    // The displayed health penalty rounds independently. Damage uses
    // the full fixed-point difference, including both units' wounds.
    let mut fractional = -wounds;

    let opp_def = opp_unit.map(|u| rules.unit(u.kind));

    // 2. Unified declarative modifiers (policies, governments, promotions, wonders, units).
    // A prospective defender loses the source fortification on movement.
    // Both Charge and the defender must see the same arrival grant.
    let defender = if attacking { opp_unit } else { Some(unit) };
    let memory = viewer
        .filter(|p| !p.visible.contains(defender_plot.index()))
        .map(|p| p.remembered[defender_plot.index()]);
    let turns = defender.map_or(0, |d| {
        if projected(d) && d.plot != defender_plot {
            crate::movement::placement::defenses(state, defender_plot, memory).1
        } else {
            d.fortified_turns
        }
    });
    if let Some(player) = state.players().get(unit.owner)
        && player.leader == Some(c6_rules::Leader::Suleiman)
    {
        let posting = player.governor_assignments[c6_rules::GovernorKind::Ibrahim as usize];
        if attacking
            && opp_is_site
            && player.has_established_promotion(posting, c6_rules::GovernorPromotion::Serasker)
            && state
                .cities()
                .get(posting)
                .is_some_and(|c| state.board().geometry().distance(c.plot, unit_plot) <= 10)
        {
            total += 10;
        }
    }
    match unit.kind {
        c6_core::UnitKind::SwedenCarolean => fractional += 3 * unit.movement.q8() as i32,
        c6_core::UnitKind::HungaryHuszar => {
            total += 3 * state.diplomacy().allies(unit.owner).count() as i32
        }
        c6_core::UnitKind::HungaryBlackArmy => {
            total += 3 * state
                .board()
                .geometry()
                .neighbors_raw(unit_plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .filter(|u| {
                    u.owner == unit.owner
                        && u.id != unit.id
                        && rules.unit(u.kind).is_combat()
                        && state.diplomacy().is_levied(u.id)
                })
                .count() as i32;
        }
        _ => {}
    }
    // GetNeighborCombatBonus counts every adjacent combat unit, including
    // the opposing combatant. Neither diplomacy nor Military Tradition gates it.
    let per_neighbor = modifiers::unit_bonus(state, unit, Channel::NeighborCombatStrength);
    if per_neighbor > 0 {
        let geo = state.board().geometry();
        let combatant = |u: &Unit| u.id != unit_id && u.hp > 0 && rules.unit(u.kind).is_combat();
        let count = if let Some(viewer) = observer {
            // Forecast the defender and escort at their destination, without
            // revealing unseen third parties or counting vacated positions.
            let view = projection.or_else(|| {
                defender.map(|d| air::Projection {
                    viewer,
                    primary: d.id,
                })
            });
            state
                .units()
                .iter()
                .filter(|(_, u)| {
                    if !combatant(u)
                        || (u.owner != viewer
                            && !state
                                .players()
                                .get(viewer)
                                .is_some_and(|p| crate::visibility::sees_unit(state, p, u)))
                    {
                        return false;
                    }
                    let plot = if view
                        .is_some_and(|v| v.primary == u.id || v.follows(state, u, defender_plot))
                    {
                        defender_plot
                    } else {
                        u.plot
                    };
                    geo.distance(unit_plot, plot) == 1
                })
                .count()
        } else {
            geo.neighbors_raw(unit_plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .filter(|u| combatant(u))
                .count()
        };
        total += per_neighbor * count as i32;
    }
    // GrantStrengthPerAdjacentUnitType counts own matching units across all layers.
    let same = modifiers::unit_bonus(state, unit, Channel::AdjacentSameUnitStrength);
    if same != 0 {
        let neighbors = state.board().geometry().neighbors_raw(unit_plot);
        total += same
            * neighbors
                .into_iter()
                .filter_map(PlotId::into_option)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .filter(|u| u.id != unit.id && u.owner == unit.owner && u.kind == unit.kind)
                .count() as i32;
    }
    total += observation::targeting_bonus(world, unit, unit_plot, observer);
    // Combat proposals carry the target plot for both participants.
    // A standalone rating without a target uses the unit's own plot.
    if let Some(effects) = state.derived().effects.unit(unit.id) {
        if opp_is_site {
            total += effects.district_strength;
        }
        if effects.hill_strength != 0
            && if attacking && opponent.is_none() {
                state.board().is_hills(unit_plot)
            } else {
                memory.map_or_else(|| state.board().is_hills(defender_plot), |m| m.hills)
            }
        {
            total += effects.hill_strength;
        }
    }
    let eval_ctx = Evaluation {
        foreign_player: opp_owner.and_then(|id| state.players().get(id)),
        observer: viewer,
        combat: Some(CombatEvalFacts {
            attacking,
            detached: unit.escort.is_some()
                && def.domain == Domain::Sea
                && projection.is_some_and(|p| {
                    state.units().get(p.primary).is_some_and(|lead| {
                        lead.id != unit.id
                            && lead.plot != defender_plot
                            && lead.escort == unit.escort
                    }) && crate::movement::projected_mooring(state, p.viewer, defender_plot)
                }),
            // Proposed combats use the weapon, even when the final result
            // is classified as air combat.
            method: (role != StrengthRole::SupportComparison).then_some(method),
            opponent: opp_def,
            opponent_fortified: attacking && turns > 0,
            opponent_is_barbarian: opp_owner
                .is_some_and(|o| modifiers::is_barbarian_player(state, o)),
            opponent_is_wounded: opp_unit.is_some_and(|u| u.hp < Unit::MAX_HP),
            opponent_is_site: opp_is_site,
            attacker_plot,
            defender_plot,
        }),
        ..Evaluation::for_unit(state, unit, unit_plot)
    };
    total += eval_ctx.sum_i32(TargetKind::Combat, Channel::CombatStrength);

    // Unlevied units remain with their city-state. Levied units belong to
    // their commander and receive the parallel unit modifier instead.
    if state
        .players()
        .get(unit.owner)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        && let Some(suzerain) = state.suzerain(unit.owner)
    {
        total += modifiers::Evaluation::for_player(state, suzerain)
            .sum_i32(TargetKind::Player, Channel::SuzerainUnitStrength);
    }
    let site_penalty = opp_is_site
        && !(attacking
            && method == AttackMode::Ranged
            && modifiers::has_ability(
                state,
                unit,
                c6_rules::RuleFlag::IgnoreRangedDistrictPenalty,
            ));
    total += matchup(def, opp_def, site_penalty, attacking, method);
    // Hold the Line attaches the same cavalry counter to adjacent friendly
    // units outside the anti-cavalry promotion class.
    if def.promotion_class != UnitClass::AntiCavalry
        && opp_def.is_some_and(c6_rules::UnitDef::cavalry_ability_class)
    {
        for p in state
            .board()
            .geometry()
            .neighbors_raw(unit_plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            for id in state.units_at(p) {
                if let Some(source) = state.units().get(id).filter(|u| {
                    u.owner == unit.owner
                        && u.hp > 0
                        && observer
                            .and_then(|id| state.players().get(id))
                            .is_none_or(|p| {
                                p.id == u.owner || crate::visibility::sees_unit(state, p, u)
                            })
                }) {
                    total += modifiers::unit_bonus(state, source, Channel::AdjacentAntiCavalry);
                }
            }
        }
    }
    if attacking {
        if amphibious
            && !def.flags.fights_embarked
            && !modifiers::has_ability(state, unit, c6_rules::RuleFlag::IgnoreShores)
        {
            total -= 10;
        }
    } else {
        if air_defense || role == StrengthRole::SupportComparison {
            if role != StrengthRole::SupportComparison {
                fractional += air::support_bonus(world, unit, defender_plot, projection);
            }
            return total * 256 + fractional;
        }
        // Defending terrain, feature, fort, fortification, and river crossing.
        // GetTerrainBonus reads the defending plot regardless of domain.
        // Unit-vs-unit resolution passes no preview text, so embarked
        // defenders also reach this point in that overload.
        total += defense_at(state, defender_plot, observer);
        total += fortification(turns);
        if method == AttackMode::Melee
            && state.board().crosses_river(attacker_plot, defender_plot)
            && !opp_unit.is_some_and(|u| {
                modifiers::has_ability(state, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
            })
        {
            total += 5;
        }
    }

    let (regular, comandante) = crate::progression::great_people::military::commanded_from(
        state,
        unit,
        if observer.is_some() {
            unit_plot
        } else {
            unit.plot
        },
        observer,
        crate::progression::great_people::military::Bonus::Strength,
    );
    total += 5 * (i32::from(regular) + i32::from(comandante));

    // 5. Flanking & Support (+2 per adjacent friendly combat unit once Military Tradition unlocked).
    if method == AttackMode::Melee
        && def.domain != Domain::Air
        && !opp_is_site
        && rules.flanking_civic.is_some_and(|c| {
            state
                .players()
                .get(unit.owner)
                .is_some_and(|p| p.has_civic(c))
        })
    {
        let allies = count_adjacent_allies(
            world,
            unit.owner,
            unit_id,
            defender_plot,
            attacking,
            observer,
        );
        fractional += adjacency_q8(state, unit, allies, attacking);
    }

    // CalculateDamage receives the signed sum of the base weapon and
    // modifiers. A fuel deficit can exceed the entire weapon rating.
    total * 256 + fractional
}

/// Intrinsic district ratings, including the fractional garrison
/// contribution. A breached wall no longer supplies an outer rating or shot.
pub fn district_ratings(
    world: crate::World<'_>,
    district_id: c6_core::DistrictId,
) -> Option<(i32, bool, i32)> {
    let state = world.state;
    let d = state.districts().get(district_id)?;
    let city = state.cities().get(d.city)?;
    let (site, walls) = if d.plot == city.plot {
        (CombatTarget::City(city.id), city.outer_hp > 0)
    } else {
        if d.max_hp <= 0 {
            return None;
        }
        (
            CombatTarget::District(d.id),
            district::outer_hp(d, city.outer_max_hp) > 0,
        )
    };
    let strength = district::defenses(world, site).strength;
    let shot = if walls {
        city_strike_strength(state, city.id)
    } else {
        0
    };
    Some((strength, walls, shot))
}

/// CityKnowledge prices a district without outer defenses ten points lower.
pub fn observed_defense(
    world: crate::World<'_>,
    actor: c6_core::PlayerId,
    plot: c6_core::PlotId,
) -> Option<(i32, i32)> {
    let site = district::target(world.state, actor, plot)?;
    let d = district::defenses(world, site);
    Some((
        (d.strength / 256 - if d.walls { 0 } else { 10 }).max(0),
        d.base,
    ))
}

/// Authoritative city defensive strength (Civ VI formula).
pub(crate) fn site_strength(world: crate::World<'_>, site: CombatTarget) -> i32 {
    district::defenses(world, site).strength / 256
}
pub fn evaluate_city_defense(world: crate::World<'_>, city_id: CityId) -> i32 {
    city_defense_profile(world, city_id).map_or(1, |(defense, _)| defense)
}

/// Total defense and the base defense modifiers used in threat evaluation.
pub fn city_defense_profile(world: crate::World<'_>, city_id: CityId) -> Option<(i32, i32)> {
    world.state.cities().get(city_id)?;
    let d = district::defenses(world, CombatTarget::City(city_id));
    Some(((d.strength + 128) >> 8, d.bonus))
}

/// CityBuild compares pressure with the ungarrisoned district. Its
/// separate excess-strength test does include the garrison, in Q8.
pub fn city_threat_profile(world: crate::World<'_>, city: CityId) -> Option<(i32, i32)> {
    world.state.cities().get(city)?;
    let d = district::defenses(world, CombatTarget::City(city));
    Some((d.base + d.bonus, d.strength - 256 * d.base))
}

/// District attack rating before battle-specific damage and bonuses.
pub fn evaluate_city_ranged_strength(state: &GameState, city_id: CityId) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    if city.outer_hp <= 0 {
        return 0;
    }
    city_strike_strength(state, city_id)
}

/// GetAttackStrength(true) ignores wall damage when delivering a missile.
pub(crate) fn city_strike_strength(state: &GameState, city_id: CityId) -> i32 {
    let city = state.cities().get(city_id).unwrap();
    let owner = state.players().get(city.owner).unwrap();
    i32::from(owner.highest_ranged_strength).max(3) + strike_bonus(state, city_id)
}

pub(super) fn strike_bonus(state: &GameState, city_id: CityId) -> i32 {
    let city = state.cities().get(city_id).unwrap();
    Evaluation::for_city(state, city.owner, city_id)
        .sum_i32(TargetKind::City, Channel::RangedStrikeStrength)
}

/// Unit-only strength modifiers also apply in neutral combat comparisons.
pub(super) fn matchup(
    def: &c6_rules::UnitDef,
    opp_def: Option<&c6_rules::UnitDef>,
    opp_is_site: bool,
    attacking: bool,
    method: AttackMode,
) -> i32 {
    let mut total = 0;
    if def.flags.ability_tags.matches(Tags::ANTI_CAVALRY)
        && opp_def.is_some_and(c6_rules::UnitDef::cavalry_ability_class)
    {
        total += 10;
    }
    if def.flags.ability_tags.matches(Tags::MELEE)
        && opp_def.is_some_and(|o| o.promotion_class == UnitClass::AntiCavalry)
    {
        total += 5;
    }
    if attacking {
        if method == AttackMode::Ranged
            && ((opp_is_site && def.domain != Domain::Sea)
                || (def.domain == Domain::Land && opp_def.is_some_and(|d| d.domain == Domain::Sea)))
        {
            total -= 17;
        }
        if method == AttackMode::Bombard && opp_def.is_some_and(|d| d.domain == Domain::Land) {
            total -= 17;
        }
    }
    total
}

pub(super) fn fortification(turns: u8) -> i32 {
    i32::from(turns.min(Unit::MAX_FORTIFY_TURNS)) * 3
}

#[test]
fn scythia_only_gains_strength_when_attacking_a_wounded_unit() {
    use c6_rules::Leader;
    let sim = crate::Simulator::new_stock_with_setup(
        crate::MatchConfig::default(),
        crate::StockSetup {
            leaders: &[Leader::Tomyris, Leader::Trajan],
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = sim.state().clone();
    let warrior = |owner| {
        s.players()
            .get(PlayerId::new(owner))
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| s.units().get(id).unwrap().kind == UnitKind::Warrior)
            .unwrap()
    };
    let unit = warrior(0);
    let enemy = warrior(1);
    let home = s.units().get(unit).unwrap().plot;
    let away = s.units().get(enemy).unwrap().plot;
    let strength = |s: &crate::state::GameState, attacking| {
        let (from, to) = if attacking {
            (home, away)
        } else {
            (away, home)
        };
        evaluate_unit_strength(
            crate::World::from_parts(s, sim.runtime()),
            unit,
            attacking,
            AttackMode::Melee,
            Some(CombatTarget::Unit(enemy)),
            from,
            to,
        )
    };
    let attack = strength(&s, true);
    let defense = strength(&s, false);
    s.world_mut(&mut crate::SimRuntime::setup())
        .set_unit_hp(enemy, 76);
    assert_eq!(strength(&s, true), attack + 5);
    assert_eq!(strength(&s, false), defense);
}

#[test]
fn hojo_uses_the_tile_under_attack_for_the_coastal_bonus() {
    use c6_rules::Leader;
    let sim = crate::Simulator::new_stock_with_setup(
        crate::MatchConfig::default(),
        crate::StockSetup {
            leaders: &[Leader::Hojo, Leader::Trajan],
            ..Default::default()
        },
    )
    .unwrap();
    let s = sim.state();
    let warrior = |owner| {
        *s.players()
            .get(PlayerId::new(owner))
            .unwrap()
            .units
            .iter()
            .find(|&&id| s.units().get(id).unwrap().kind == UnitKind::Warrior)
            .unwrap()
    };
    let b = s.board();
    let (shore, inland) = (0..b.geometry().plot_count())
        .map(|i| PlotId::new(i as u32))
        .filter(|&p| b.is_coastal_land(p))
        .find_map(|p| {
            b.geometry()
                .neighborhood(p, 1)
                .find(|&to| b.is_passable_land(to) && !b.is_coastal_land(to))
                .map(|to| (p, to))
        })
        .unwrap();
    let attack = |from, to| {
        evaluate_unit_strength(
            crate::World::from_parts(s, sim.runtime()),
            warrior(0),
            true,
            AttackMode::Melee,
            Some(CombatTarget::Unit(warrior(1))),
            from,
            to,
        )
    };
    assert_eq!(attack(inland, shore), attack(shore, inland) + 5);
}
