use super::*;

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
            if other.owner != owner || other.hp <= 0 {
                continue;
            }
            let def = rules.unit(other.kind);
            if !def.is_combat() || def.domain == Domain::Air {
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
    let b = state.board();
    let mut bonus = 0;
    if b.is_hills(plot) {
        bonus += 3;
    }
    bonus += b.feature(plot).defense_modifier();
    if let Some(imp) = b.improvement(plot)
        && !b.is_improvement_pillaged(plot)
    {
        bonus += rules.improvement(imp).defense_bonus;
    }
    bonus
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
        / 256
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
    Primary,
    SupportComparison,
    AgainstBattery,
    MissileDefense,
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
    let Some(unit) = state.units().get(unit_id) else {
        return 0;
    };
    let def = rules.unit(unit.kind);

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
    let air_defense = !attacking && (def.domain == Domain::Air || (anti_air && vs_air));
    let intelligence = if air_defense {
        0
    } else {
        opp_owner.map_or(0, |target| {
            crate::diplomacy::intelligence::combat_bonus(rules, state, unit.owner, target)
        })
    };

    if method == AttackMode::Theological {
        let alliance = state
            .diplomacy()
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
            * (theology::strength(rules, state, unit) + intelligence + 10 * i32::from(alliance));
    }

    // 1. Base strength for this role.
    let base = if attacking {
        match method {
            AttackMode::Melee => def.melee as i32,
            AttackMode::Ranged if role == StrengthRole::AgainstBattery => def.melee as i32,
            AttackMode::Ranged => def.ranged as i32,
            AttackMode::Bombard => def.bombard as i32,
            AttackMode::Theological => unreachable!(),
        }
    } else if anti_air {
        air::anti_air_strength(rules, state, unit)
    } else if unit.embarked
        && !def.flags.fights_embarked
        && def.formation != c6_rules::FormationClass::Support
    {
        embarked_strength(state, unit)
    } else {
        def.melee as i32
    };
    if base <= 0 {
        return 0;
    }

    let mut total = base + intelligence;
    if unit.fuel_penalty != 0
        && state
            .players()
            .get(unit.owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
    {
        total -= i32::from(unit.fuel_penalty);
    }
    let mut fractional = 0;
    if def.domain == Domain::Air || vs_air || role != StrengthRole::Primary {
        fractional -= wound_q8(rules, state, unit, i32::from(Unit::MAX_HP - unit.hp));
    } else if unit.hp < Unit::MAX_HP {
        let discount = modifiers::unit_bonus(rules, state, unit, Channel::WoundPenaltyDiscount);
        total += health_penalty(unit.hp, Unit::MAX_HP) * (100 - discount) / 100;
    }

    let opp_def = opp_unit.map(|u| rules.unit(u.kind));
    let opp_class = opp_def.map(|d| d.class);

    // 2. Unified declarative modifiers (policies, governments, promotions, wonders, units).
    let unit_plot = air::position(rules, state, unit);
    let eval_ctx = EvalContext {
        friendly_territory: None,
        enemy_territory: None,
        adjacency: 0,
        work: None,
        player: unit.owner,
        foreign_player: opp_owner,
        city: state.board().city_owner(unit_plot),
        unit: Some(unit_id),
        plot: Some(unit_plot),
        target_unit_kind: Some(unit.kind),
        great_person: None,
        combat: Some(CombatEvalFacts {
            attacking,
            method: (role != StrengthRole::SupportComparison).then_some(method),
            opponent_owner: opp_owner,
            opponent_class: opp_class,
            opponent_era: opp_def.map(|d| d.era),
            opponent_domain: opp_def.map(|d| d.domain),
            opponent_anti_air: opp_def.is_some_and(|d| d.flags.anti_air_class),
            opponent_fortified: opp_unit.is_some_and(|u| u.fortified_turns > 0),
            opponent_is_barbarian: opp_owner
                .is_some_and(|o| modifiers::is_barbarian_player(state, o)),
            opponent_is_wounded: opp_unit.is_some_and(|u| u.hp < Unit::MAX_HP),
            opponent_is_site: opp_is_site,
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

    // Formation bonuses in the global modifier table describe normal combat.
    // Both AA formation levels instead contribute +7 via GetAntiAirCombat.
    if anti_air {
        total -= match unit.formation {
            c6_rules::MilitaryFormation::Single => 0,
            c6_rules::MilitaryFormation::Corps => 10,
            c6_rules::MilitaryFormation::Army => 17,
        };
    }
    total += matchup(def, opp_def, opp_is_site, attacking, method);
    if attacking {
        if method == AttackMode::Melee
            && unit.embarked
            && !modifiers::has_ability(rules, state, unit, c6_rules::RuleFlag::IgnoresRiverPenalty)
        {
            total -= 10;
        }
    } else {
        if air_defense || role == StrengthRole::SupportComparison {
            if role != StrengthRole::SupportComparison {
                fractional += air::support_bonus(rules, state, runtime, unit, defender_plot);
            }
            return (total * 256 + fractional).max(256);
        }
        // Defending terrain, feature, fort, fortification, and river crossing.
        if !unit.embarked && def.domain == Domain::Land {
            total += terrain_defense_bonus(rules, state, defender_plot);
            total += (unit.fortified_turns.min(2) as i32) * 3;
        }
        if method == AttackMode::Melee
            && state.board().crosses_river(attacker_plot, defender_plot)
            && !opp_unit.is_some_and(|u| {
                modifiers::has_ability(rules, state, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
            })
        {
            total += 5;
        }
    }

    // 4. Great General aura (+5 CS for land combat units within 2 tiles of friendly Great General).
    if def.domain == Domain::Land {
        let mut has_general = false;
        state
            .board()
            .geometry()
            .for_each_in_radius(unit.plot, 2, |p, _| {
                if has_general {
                    return;
                }
                for uid in runtime.units_at(p) {
                    if let Some(other) = state.units().get(uid)
                        && other.owner == unit.owner
                        && rules.unit(other.kind).flags.general_aura
                    {
                        has_general = true;
                        break;
                    }
                }
            });
        if has_general {
            total += 5;
        }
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
        );
        total += allies * 2;
    }

    (total * 256 + fractional).max(256)
}

/// Authoritative city defensive strength (Civ VI formula).
pub fn evaluate_city_defense(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 1;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return 1;
    };
    let mut base = (owner.highest_melee_strength as i32 - 10).max(10);

    // Garrisoned friendly combat unit can raise city base defense.
    for uid in runtime.units_at(city.plot) {
        if let Some(u) = state.units().get(uid)
            && u.owner == city.owner
        {
            let def = rules.unit(u.kind);
            if def.melee > 0 && def.domain != Domain::Air {
                let garrison_cs = def.melee as i32 + health_penalty(u.hp, Unit::MAX_HP);
                base = base.max(garrison_cs);
            }
        }
    }

    // Operating buildings defense (Palace +3, Ancient Walls +3, Medieval Walls +3, etc.).
    for b_idx in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(b_idx) {
            base += rules.buildings[b_idx].defense;
        }
    }

    // +2 per completed unpillaged non-center district.
    let extra_districts = city
        .districts
        .iter()
        .filter(|&&did| {
            state
                .districts()
                .get(did)
                .is_some_and(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
        })
        .count() as i32;
    base += extra_districts * 2;

    // Hill bonus on city tile.
    if state.board().is_hills(city.plot) {
        base += 3;
    }

    if city.outer_max_hp > 0
        && city
            .buildings
            .iter_ones()
            .any(|i| rules.buildings[i].outer_defense_hp > 0 && rules.buildings[i].defense > 0)
    {
        base += modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::OuterDefenseStrength,
            &EvalContext::for_city(city.owner, city_id),
        );
    }

    base += modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::CombatStrength,
        &EvalContext::for_city(city.owner, city_id),
    );

    // Wounded city penalty.
    let hp_pen = health_penalty(city.hp, city.max_hp);
    (base + hp_pen).max(1)
}

/// Authoritative city ranged strike strength.
pub fn evaluate_city_ranged_strength(state: &GameState, city_id: CityId) -> i32 {
    city_strike_strength(c6_rules::stock_rules().0, state, city_id)
}

pub(super) fn city_strike_strength(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> i32 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return 0;
    };
    let base = (owner.highest_ranged_strength as i32)
        .max((owner.highest_melee_strength as i32 - 10).max(15));
    let pen = if city.outer_max_hp > 0 && city.outer_hp > 0 {
        health_penalty(city.outer_hp, city.outer_max_hp)
    } else {
        health_penalty(city.hp, city.max_hp)
    };
    let bonus = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::RangedStrikeStrength,
        &EvalContext::for_city(city.owner, city_id),
    );
    (base + pen + bonus).max(1)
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
    let opp_class = opp_def.map(|o| o.class);
    if let Some(oc) = opp_class {
        match (def.class, oc) {
            (UnitClass::AntiCavalry, UnitClass::LightCavalry | UnitClass::HeavyCavalry) => {
                total += 10;
            }
            (UnitClass::Melee, UnitClass::AntiCavalry) => {
                total += 5;
            }
            _ => {}
        }
    }
    if attacking {
        if method == AttackMode::Ranged
            && (def.class == UnitClass::Ranged || def.domain == Domain::Air)
        {
            if opp_is_site
                || (def.domain == Domain::Land && opp_def.is_some_and(|d| d.domain == Domain::Sea))
            {
                total -= 17;
            }
        }
        if method == AttackMode::Bombard
            && (def.class == UnitClass::Siege || def.domain == Domain::Air)
            && opp_def.is_some_and(|d| d.domain == Domain::Land)
        {
            total -= 17;
        }
    }
    total
}
