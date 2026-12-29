use super::*;
use c6_rules::AbilityTags as Tags;

/// Health damage penalty: up to `-10` CS linearly with missing HP.
#[inline]
pub fn health_penalty(hp: i16, max_hp: i16) -> i32 {
    if hp >= max_hp || max_hp <= 0 {
        return 0;
    }
    let missing = (max_hp - hp).max(0) as i32;
    let pct_damaged = (missing * 100) / max_hp as i32;
    -(pct_damaged / 10)
}

/// Count friendly adjacent combat units for Flanking/Support using `SimRuntime::units_at` (O(1) spatial!).
fn count_adjacent_allies(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    owner: PlayerId,
    exclude: UnitId,
    around: PlotId,
    flanking: bool,
    observer: Option<PlayerId>,
) -> i32 {
    let mut count = 0i32;
    for n in state.board().geometry().neighbors_raw(around) {
        let Some(n) = n.into_option() else { continue };
        for uid in runtime.units_at(n) {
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
                    || !crate::movement::projected_mooring(rules, state, viewer, around))
            {
                continue;
            }
            if other.owner != owner
                || other.hp <= 0
                || observer
                    .and_then(|id| state.players().get(id))
                    .is_some_and(|p| {
                        p.id != other.owner && !crate::visibility::sees_unit(rules, state, p, other)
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
pub fn terrain_defense_bonus(rules: &CompiledRules, state: &GameState, plot: PlotId) -> i32 {
    defense_at(rules, state, plot, None)
}

fn defense_at(
    rules: &CompiledRules,
    state: &GameState,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> i32 {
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
    bonus + crate::movement::placement::defenses(rules, state, plot, memory).0
}

/// Single authoritative combat strength evaluator for a unit (used by BOTH forecast and resolution).
pub fn evaluate_unit_strength(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
) -> i32 {
    (unit_strength_q8(
        rules,
        state,
        runtime,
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
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    unit: &c6_rules::UnitDef,
) -> i32 {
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

pub(super) fn formation_bonus(formation: c6_rules::MilitaryFormation) -> i32 {
    match formation {
        c6_rules::MilitaryFormation::Single => 0,
        c6_rules::MilitaryFormation::Corps => 10,
        c6_rules::MilitaryFormation::Army => 17,
    }
}

/// GetCombat and GetRangedCombat include the owner's modified rank
/// strength. GetBombardCombat and GetAntiAirCombat use only stock ranks.
pub(super) fn rank_modifier(r: &CompiledRules, s: &GameState, u: &Unit) -> i32 {
    if u.formation == c6_rules::MilitaryFormation::Single {
        return 0;
    }
    if u.id == c6_core::UnitId::NONE {
        let mut ctx = modifiers::EvalContext::for_player(u.owner);
        ctx.target_unit_kind = Some(u.kind);
        ctx.delayed_formation = Some(u.formation);
        return modifiers::sum_i32(r, s, TargetKind::Unit, Channel::FormationStrength, &ctx);
    }
    modifiers::unit_bonus(r, s, u, Channel::FormationStrength)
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

pub(super) fn wound_q8(rules: &CompiledRules, state: &GameState, u: &Unit, damage: i32) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let discount = modifiers::unit_bonus(rules, state, u, Channel::WoundPenaltyDiscount);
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
    pub(super) fn defender_embarked(
        self,
        r: &CompiledRules,
        s: &GameState,
        u: &Unit,
        plot: PlotId,
    ) -> bool {
        match self {
            Self::Projected(viewer) => crate::movement::projected_embarked(r, s, viewer, u, plot),
            _ => u.embarked,
        }
    }
}

// Player effects enter the proposed combat exactly once per side.
// They do not affect the underlying district or garrison rating.
pub(super) fn player_strength(
    r: &CompiledRules,
    s: &GameState,
    owner: c6_core::PlayerId,
    opposing_unit: Option<&Unit>,
) -> i32 {
    // The Military Alliance effect adjusts the player's proposed strength.
    // Its versus-type requirement accepts only unit-on-unit proposals,
    // including religious combat, and excludes both locations and districts.
    let mut ctx = EvalContext::for_player(owner);
    ctx.foreign_player = opposing_unit.map(|u| u.owner);
    modifiers::sum_i32(r, s, TargetKind::Player, Channel::CombatStrength, &ctx)
}

// A support comparison has no target plot in XP2. Positional support and
// local city air defense only enter the subsequent damage calculation.
pub(super) fn unit_strength_q8(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
    role: StrengthRole,
) -> i32 {
    observed_strength_q8(
        rules,
        state,
        runtime,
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
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit_id: UnitId,
    attacking: bool,
    method: AttackMode,
    opponent: Option<CombatTarget>,
    attacker_plot: PlotId,
    defender_plot: PlotId,
    role: StrengthRole,
    projection: Option<air::Projection>,
) -> i32 {
    let Some(unit) = state.units().get(unit_id) else {
        return 0;
    };
    let def = rules.unit(unit.kind);

    let embarked = if attacking {
        unit.embarked
    } else {
        role.defender_embarked(rules, state, unit, defender_plot)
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
            crate::diplomacy::intelligence::combat_bonus(rules, state, unit.owner, target)
        })
    };

    let player_bonus = intelligence
        + player_strength(rules, state, unit.owner, opp_unit)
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
        return 256
            * (theology::strength(
                rules,
                state,
                runtime,
                unit,
                attacker_plot,
                defender_plot,
                attacking,
                observer,
            ) + player_bonus
                + 10 * i32::from(alliance))
            - wound_q8(rules, state, unit, i32::from(Unit::MAX_HP - unit.hp));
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
        air::anti_air_strength(rules, state, unit)
    } else if use_embarked {
        embarked_strength(state, unit)
    } else {
        def.melee as i32
    };
    let base = if !anti_air && (!attacking || method == AttackMode::Melee) {
        base + melee_base_bonus(rules, state, unit.owner, def)
    } else {
        base
    };
    if base <= 0 {
        return 0;
    }

    let base = if anti_air || (attacking && method == AttackMode::Bombard) {
        base
    } else {
        base + rank_modifier(rules, state, unit)
    };

    // The district overload of GetDefenseStrengthModifier returns after
    // wounds and fuel for vulnerable transports. GetCombat(false) already
    // includes their formation, but proposals (including drones) never apply.
    let fuel = if state
        .players()
        .get(unit.owner)
        .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
    {
        unit.fuel_penalty.max(0)
    } else {
        0
    };
    let wounds = wound_q8(rules, state, unit, i32::from(Unit::MAX_HP - unit.hp));
    if !attacking && opp_is_site && embarked && !def.flags.fights_embarked {
        let transport = if anti_air {
            base
        } else {
            base + formation_bonus(unit.formation)
        };
        return (transport - fuel) * 256 - wounds;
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
        let per_luxury = modifiers::unit_bonus(rules, state, unit, Channel::OwnedLuxuryAttack);
        if per_luxury > 0
            && let Some(p) = state.players().get(unit.owner)
        {
            let owned = crate::economy::luxuries::inventory(rules, state, p)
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
    let opp_class = opp_def.map(|d| d.promotion_class);

    // 2. Unified declarative modifiers (policies, governments, promotions, wonders, units).
    // A prospective defender loses the source fortification on movement.
    // Both Charge and the defender must see the same arrival grant.
    let defender = if attacking { opp_unit } else { Some(unit) };
    let memory = observer
        .and_then(|id| state.players().get(id))
        .filter(|p| !p.visible.contains(defender_plot.index()))
        .map(|p| p.remembered[defender_plot.index()]);
    let projected = |u: &Unit| {
        observer.is_some()
            && projection
                .is_none_or(|p| p.primary == u.id || p.follows(rules, state, u, defender_plot))
    };
    let turns = defender.map_or(0, |d| {
        if projected(d) && d.plot != defender_plot {
            crate::movement::placement::defenses(rules, state, defender_plot, memory).1
        } else {
            d.fortified_turns
        }
    });
    let unit_plot = if !attacking && projected(unit) {
        defender_plot
    } else {
        air::position(rules, state, unit)
    };
    // GetNeighborCombatBonus counts every adjacent combat unit, including
    // the opposing combatant. Neither diplomacy nor Military Tradition gates it.
    let per_neighbor = modifiers::unit_bonus(rules, state, unit, Channel::NeighborCombatStrength);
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
                                .is_some_and(|p| crate::visibility::sees_unit(rules, state, p, u)))
                    {
                        return false;
                    }
                    let plot = if view.is_some_and(|v| {
                        v.primary == u.id || v.follows(rules, state, u, defender_plot)
                    }) {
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
                .flat_map(|p| runtime.units_at(p))
                .filter_map(|id| state.units().get(id))
                .filter(|u| combatant(u))
                .count()
        };
        total += per_neighbor * count as i32;
    }
    // GrantStrengthPerAdjacentUnitType counts own matching units across all layers.
    let same = modifiers::unit_bonus(rules, state, unit, Channel::AdjacentSameUnitStrength);
    if same != 0 {
        let neighbors = state.board().geometry().neighbors_raw(unit_plot);
        total += same
            * neighbors
                .into_iter()
                .filter_map(PlotId::into_option)
                .flat_map(|p| runtime.units_at(p))
                .filter_map(|id| state.units().get(id))
                .filter(|u| u.id != unit.id && u.owner == unit.owner && u.kind == unit.kind)
                .count() as i32;
    }
    total += observation::targeting_bonus(rules, state, runtime, unit, unit_plot, observer);
    // Combat proposals carry the target plot for both participants.
    // A standalone rating without a target uses the unit's own plot.
    total += state
        .unit_grants(unit.id)
        .training
        .strength(if attacking && opponent.is_none() {
            state.board().is_hills(unit_plot)
        } else {
            memory.map_or_else(|| state.board().is_hills(defender_plot), |m| m.hills)
        });
    let eval_ctx = EvalContext {
        prior_city_state_bonus: None,
        friendly_territory: None,
        unit_ground: None,
        aura_observer: observer,
        enemy_territory: None,
        at_war_with_plot_owner: None,
        adjacency: 0,
        work: None,
        player: unit.owner,
        foreign_player: opp_owner,
        city: state.board().city_owner(unit_plot),
        unit: Some(unit_id),
        plot: Some(unit_plot),
        target_unit_kind: Some(unit.kind),
        delayed_formation: None,
        production: None,
        great_person: None,
        combat: Some(CombatEvalFacts {
            observer,
            attacking,
            detached: unit.escort.is_some()
                && def.domain == Domain::Sea
                && projection.is_some_and(|p| {
                    state.units().get(p.primary).is_some_and(|lead| {
                        lead.id != unit.id
                            && lead.plot != defender_plot
                            && lead.escort == unit.escort
                    }) && crate::movement::projected_mooring(rules, state, p.viewer, defender_plot)
                }),
            // Proposed combats use the weapon, even when the final result
            // is classified as air combat.
            method: (role != StrengthRole::SupportComparison).then_some(method),
            opponent_owner: opp_owner,
            opponent_class: opp_class,
            // OpponentIsStronger compares both definitions' Combat values,
            // even for ranged attacks. Formations and wounds have no effect.
            opponent_is_stronger: opp_def.is_some_and(|d| d.melee > def.melee),
            // OpponentEraAtLeast uses prerequisites, including neither
            // the player's current era nor a fallback for free units.
            opponent_era: opp_def.and_then(|d| {
                d.prereq_tech
                    .map(|t| rules.tech(t).era)
                    .max(d.prereq_civic.map(|c| rules.civic(c).era))
            }),
            opponent_domain: opp_def.map(|d| d.domain),
            opponent_anti_air: opp_def.is_some_and(|d| d.flags.anti_air_class),
            opponent_fortified: attacking && turns > 0,
            opponent_is_barbarian: opp_owner
                .is_some_and(|o| modifiers::is_barbarian_player(state, o)),
            opponent_is_wounded: opp_unit.is_some_and(|u| u.hp < Unit::MAX_HP),
            opponent_is_site: opp_is_site,
            attacker_plot,
            defender_plot,
        }),
    };
    total += modifiers::sum_i32(
        rules,
        state,
        TargetKind::Combat,
        Channel::CombatStrength,
        &eval_ctx,
    );

    // Unlevied units remain with their city-state. Levied units belong to
    // their commander and receive the parallel unit modifier instead.
    if state
        .players()
        .get(unit.owner)
        .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
        && let Some(suzerain) = state.suzerain(unit.owner)
    {
        total += modifiers::sum_i32(
            rules,
            state,
            TargetKind::Player,
            Channel::SuzerainUnitStrength,
            &modifiers::EvalContext::for_player(suzerain),
        );
    }
    // Formation bonuses in the global modifier table describe normal combat.
    // Both AA formation levels instead contribute +7 via GetAntiAirCombat.
    if anti_air {
        total -= formation_bonus(unit.formation);
    }
    let site_penalty = opp_is_site
        && !(attacking
            && method == AttackMode::Ranged
            && modifiers::has_ability(
                rules,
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
            for id in runtime.units_at(p) {
                if let Some(source) = state.units().get(id).filter(|u| {
                    u.owner == unit.owner
                        && u.hp > 0
                        && observer
                            .and_then(|id| state.players().get(id))
                            .is_none_or(|p| {
                                p.id == u.owner || crate::visibility::sees_unit(rules, state, p, u)
                            })
                }) {
                    total +=
                        modifiers::unit_bonus(rules, state, source, Channel::AdjacentAntiCavalry);
                }
            }
        }
    }
    if attacking {
        if amphibious
            && !def.flags.fights_embarked
            && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::IgnoreShores)
        {
            total -= 10;
        }
    } else {
        if air_defense || role == StrengthRole::SupportComparison {
            if role != StrengthRole::SupportComparison {
                fractional +=
                    air::support_bonus(rules, state, runtime, unit, defender_plot, projection);
            }
            return total * 256 + fractional;
        }
        // Defending terrain, feature, fort, fortification, and river crossing.
        // GetTerrainBonus reads the defending plot regardless of domain.
        // Unit-vs-unit resolution passes no preview text, so embarked
        // defenders also reach this point in that overload.
        total += defense_at(rules, state, defender_plot, observer);
        total += fortification(turns);
        if method == AttackMode::Melee
            && state.board().crosses_river(attacker_plot, defender_plot)
            && !opp_unit.is_some_and(|u| {
                modifiers::has_ability(rules, state, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
            })
        {
            total += 5;
        }
    }

    if crate::progression::great_people::military::commanded_from(
        rules,
        state,
        unit,
        if observer.is_some() {
            unit_plot
        } else {
            unit.plot
        },
        observer,
    ) {
        total += 5;
    }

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
            rules,
            state,
            runtime,
            unit.owner,
            unit_id,
            defender_plot,
            attacking,
            observer,
        );
        let percent = if allies > 0 {
            modifiers::unit_bonus(
                rules,
                state,
                unit,
                if attacking {
                    Channel::FlankingPercent
                } else {
                    Channel::SupportPercent
                },
            )
        } else {
            0
        };
        total += allies * 2 * (100 + percent) / 100;
    }

    // CalculateDamage receives the signed sum of the base weapon and
    // modifiers. A fuel deficit can exceed the entire weapon rating.
    total * 256 + fractional
}

/// Intrinsic district ratings, including the fractional garrison
/// contribution. A breached wall no longer supplies an outer rating or shot.
pub fn district_ratings(
    rules: &CompiledRules,
    state: &GameState,
    rt: &SimRuntime,
    district_id: c6_core::DistrictId,
) -> Option<(i32, bool, i32)> {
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
    let strength = district::defenses(rules, state, rt, site).strength;
    let shot = if walls {
        city_strike_strength(rules, state, city.id)
    } else {
        0
    };
    Some((strength, walls, shot))
}

/// CityKnowledge prices a district without outer defenses ten points lower.
pub fn observed_defense(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: c6_core::PlayerId,
    plot: c6_core::PlotId,
) -> Option<(i32, i32)> {
    let site = district::target(r, s, actor, plot)?;
    let d = district::defenses(r, s, rt, site);
    Some((
        (d.strength / 256 - if d.walls { 0 } else { 10 }).max(0),
        d.base,
    ))
}

/// Authoritative city defensive strength (Civ VI formula).
pub(crate) fn site_strength(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    site: CombatTarget,
) -> i32 {
    district::defenses(r, s, rt, site).strength / 256
}
pub fn evaluate_city_defense(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i32 {
    city_defense_profile(rules, state, runtime, city_id).map_or(1, |(defense, _)| defense)
}

/// Total defense and the base defense modifiers used in threat evaluation.
pub fn city_defense_profile(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> Option<(i32, i32)> {
    state.cities().get(city_id)?;
    let d = district::defenses(rules, state, runtime, CombatTarget::City(city_id));
    Some(((d.strength + 128) >> 8, d.bonus))
}

/// CityBuild compares pressure with the ungarrisoned district. Its
/// separate excess-strength test does include the garrison, in Q8.
pub fn city_threat_profile(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    city: CityId,
) -> Option<(i32, i32)> {
    s.cities().get(city)?;
    let d = district::defenses(r, s, rt, CombatTarget::City(city));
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
    city_strike_strength(c6_rules::stock_rules().0, state, city_id)
}

/// GetAttackStrength(true) ignores wall damage when delivering a missile.
pub(crate) fn city_strike_strength(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> i32 {
    let city = state.cities().get(city_id).unwrap();
    let owner = state.players().get(city.owner).unwrap();
    i32::from(owner.highest_ranged_strength).max(3) + strike_bonus(rules, state, city_id)
}

pub(super) fn strike_bonus(rules: &CompiledRules, state: &GameState, city_id: CityId) -> i32 {
    let city = state.cities().get(city_id).unwrap();
    modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::RangedStrikeStrength,
        &EvalContext::for_city(city.owner, city_id),
    )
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
    let sim = crate::Simulator::new_stock_with_leaders(
        crate::MatchConfig::default(),
        &[Leader::Tomyris, Leader::Trajan],
    );
    let mut s = sim.state().clone();
    let warrior = |owner| {
        s.players()
            .get(PlayerId::new(owner))
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| s.units().get(id).unwrap().kind == sim.stock_ids().warrior)
            .unwrap()
    };
    let unit = warrior(0);
    let enemy = warrior(1);
    let home = s.units().get(unit).unwrap().plot;
    let away = s.units().get(enemy).unwrap().plot;
    let strength = |s: &c6_state::GameState, attacking| {
        let (from, to) = if attacking {
            (home, away)
        } else {
            (away, home)
        };
        evaluate_unit_strength(
            sim.rules(),
            s,
            sim.runtime(),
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
    s.world_mut(&mut c6_state::DeltaLog::new())
        .edit_unit(enemy, |u| u.hp = 76);
    assert_eq!(strength(&s, true), attack + 5);
    assert_eq!(strength(&s, false), defense);
}

#[test]
fn hojo_uses_the_tile_under_attack_for_the_coastal_bonus() {
    use c6_rules::Leader;
    let sim = crate::Simulator::new_stock_with_leaders(
        crate::MatchConfig::default(),
        &[Leader::Hojo, Leader::Trajan],
    );
    let s = sim.state();
    let warrior = |owner| {
        *s.players()
            .get(PlayerId::new(owner))
            .unwrap()
            .units
            .iter()
            .find(|&&id| s.units().get(id).unwrap().kind == sim.stock_ids().warrior)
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
            sim.rules(),
            s,
            sim.runtime(),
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
