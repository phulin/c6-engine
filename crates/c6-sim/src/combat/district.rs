//! A defensible district has its own garrison and damage counters. Its
//! outer defense capacity follows the city, even when walls are added later.
use super::*;
use crate::state::{District, PlayerKind};
use c6_core::DistrictId;

pub(super) struct Defenses {
    pub owner: PlayerId,
    pub capacity: i16,
    /// District::GetDefenseStrength(false), before battle modifiers.
    pub strength: i32,
    pub walls: bool,
    battle: i32,
    pub base: i32,
    pub bonus: i32,
    pub hp: i16,
    pub max_hp: i32,
    pub mitigation: i32,
}

impl Defenses {
    pub(super) fn against(&self, r: &CompiledRules, s: &GameState, attacker: PlayerId) -> i32 {
        self.strength
            + self.battle
            + 256
                * (strength::player_strength(r, s, self.owner, None)
                    + s.congress().emergency_strength(self.owner, attacker, false))
    }

    /// Combat::Results retains the outer hit even on a breach. The
    /// district clamps damage during resolution, after both rolls.
    pub(super) fn hits(
        &self,
        attack: i32,
        defense: i32,
        bypass: bool,
        wall_percent: i32,
        mut roll: impl FnMut() -> i32,
    ) -> (i32, i32) {
        let inner = damage::damage_q8(
            attack,
            defense,
            roll(),
            self.max_hp,
            if bypass { 0 } else { self.mitigation },
        );
        let wall = damage::damage_q8(attack, defense, roll(), self.max_hp, 0) * wall_percent / 100;
        (inner, wall)
    }
}

pub(crate) fn outer_hp(d: &District, capacity: i16) -> i16 {
    if d.max_hp <= 0 {
        return 0;
    }
    let damage = d.outer_max_hp - d.outer_hp;
    (capacity - damage).clamp(0, capacity)
}

pub(crate) fn can_garrison(rules: &CompiledRules, u: &Unit, include_air: bool) -> bool {
    let def = rules.unit(u.kind);
    u.hp > 0
        && (def.domain != Domain::Air || include_air)
        && def.on_primary_layer()
        && def.is_combat()
}

pub(crate) fn garrison<'a>(
    world: crate::World<'a>,
    plot: PlotId,
    include_air: bool,
) -> Option<&'a Unit> {
    let rules = world.rules;
    let s = world.state;
    world
        .runtime
        .units_at(plot)
        .filter_map(|id| s.units().get(id))
        .filter(|u| can_garrison(rules, u, include_air))
        .min_by_key(|u| std::cmp::Reverse(air::combat_base(rules, s, u)))
}

pub(super) fn defenses(world: crate::World<'_>, target: CombatTarget) -> Defenses {
    let rules = world.rules;
    let s = world.state;
    let (city, plot, hp, max_hp, outer_hp) = match target {
        CombatTarget::City(id) => {
            let c = s.cities().get(id).unwrap();
            (c, c.plot, c.hp, c.max_hp, c.outer_hp)
        }
        CombatTarget::District(id) => {
            let d = s.districts().get(id).unwrap();
            let c = s.cities().get(d.city).unwrap();
            (c, d.plot, d.hp, d.max_hp, outer_hp(d, c.outer_max_hp))
        }
        _ => unreachable!("district defenses require a district or city"),
    };
    let owner = s.players().get(city.owner).unwrap();
    let militia = if owner.kind == PlayerKind::FreeCities {
        s.players().get(city.original_owner).unwrap_or(owner)
    } else {
        owner
    };
    let militia_base = i32::from(militia.highest_melee_strength) - 10;
    let mut base = 256 * militia_base;
    // Selection compares combat ratings first. Wounds affect only the
    // chosen garrison's contribution. Aircraft cannot supply that rating.
    let ground = garrison(world, plot, false);

    if let Some(u) = ground {
        let rating = air::combat_base(rules, s, u) * 256
            - strength::wound_q8(rules, s, u, i32::from(Unit::MAX_HP - u.hp));
        base = base.max(rating);
    }
    let ctx = EvalContext::for_city(city.owner, city.id);
    let mut bonus = 0;
    if outer_hp > 0 {
        let walls = city
            .buildings
            .iter_ones()
            .map(|i| rules.buildings[i].defense)
            .sum::<i32>();
        if walls > 0 {
            bonus += walls
                + modifiers::sum_i32(
                    rules,
                    s,
                    TargetKind::City,
                    Channel::OuterDefenseStrength,
                    &ctx,
                );
        }
    }
    for d in city
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed && !d.pillaged)
    {
        bonus += i32::from(rules.district(d.kind).city_strength);
    }
    if owner.kind == PlayerKind::CityState {
        bonus += s.most_envoys(city.owner);
    }
    bonus += modifiers::sum_i32(rules, s, TargetKind::City, Channel::CombatStrength, &ctx);
    let percent = i32::from(max_hp - hp) * 100 / i32::from(max_hp);
    // The damage modifier uses GetGarrisonedUnit, independently of
    // the non-air selection for the base rating.
    let wound = if percent == 0 {
        0
    } else {
        garrison(world, plot, true).map_or_else(
            || strength::damage_fraction_q8(percent) * 10,
            |u| strength::wound_q8(rules, s, u, percent),
        )
    };
    let mitigation = if city.outer_max_hp > 0 {
        i32::from(outer_hp) * 256 / i32::from(city.outer_max_hp)
    } else {
        0
    };
    Defenses {
        owner: city.owner,
        capacity: city.outer_max_hp,
        base: militia_base,
        strength: base + bonus * 256,
        battle: strength::terrain_defense_bonus(rules, s, plot) * 256 - wound,
        walls: outer_hp > 0,
        bonus,
        hp,
        max_hp: i32::from(max_hp),
        mitigation,
    }
}

pub(super) fn apply(w: &mut WorldMut<'_>, target: CombatTarget, hit: &CombatForecast) {
    let s = w.state();
    let (city, district) = match target {
        CombatTarget::City(id) => (id, s.board().district(s.cities().get(id).unwrap().plot)),
        CombatTarget::District(id) => (s.districts().get(id).unwrap().city, Some(id)),
        _ => unreachable!(),
    };
    let capacity = s.cities().get(city).unwrap().outer_max_hp;
    let turn = s.turn();
    let center = matches!(target, CombatTarget::City(_));
    let apply_hit = |hp: i16, outer: i16| {
        (
            (hp - hit.defender_damage as i16).max(0),
            (outer - hit.wall_damage as i16).max(0),
        )
    };
    if let Some(id) = district {
        w.edit_district(id, |d| {
            // ChangeDamage starts the repair cooldown even at maximum
            // damage. A site without outer capacity skips that call.
            if hit.defender_damage > 0 || capacity > 0 && hit.wall_damage > 0 {
                d.last_damage_turn = Some(turn);
            }
            if !center {
                (d.hp, d.outer_hp) = apply_hit(d.hp, outer_hp(d, capacity));
                d.outer_max_hp = capacity;
            }
        });
    }
    if center {
        w.edit_city(city, |c| (c.hp, c.outer_hp) = apply_hit(c.hp, c.outer_hp));
    }
}

pub(crate) fn target(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    plot: PlotId,
) -> Option<CombatTarget> {
    let b = s.board();
    if !s.is_at_war(actor, b.owner(plot)?) {
        return None;
    }
    if let Some((id, _)) = s.city_at_plot(plot) {
        return Some(CombatTarget::City(id));
    }
    let d = s.districts().get(b.district(plot)?)?;
    (d.completed && !d.pillaged && d.max_hp > 0 && rules.district(d.kind).defensible)
        .then_some(CombatTarget::District(d.id))
}

pub(super) fn experience(
    r: &CompiledRules,
    s: &GameState,
    id: UnitId,
    owner: PlayerId,
    captured: bool,
) -> u16 {
    let u = s.units().get(id).unwrap();
    if !super::experience::eligible(r, u) {
        return 0;
    }
    let xp = if u.level >= 1
        && s.players()
            .get(owner)
            .is_some_and(|p| p.kind == PlayerKind::FreeCities)
    {
        1
    } else if captured {
        10
    } else {
        3
    };
    super::experience::modified(r, s, u, xp, true)
}

/// District::ChangeDamage applies CanRaze to the defending city, before
/// any transfer. A prior major strike may already have left it at zero,
/// in which case the signed delta restores one HP.
pub(super) fn garrison_damage(
    s: &GameState,
    attacker: PlayerId,
    target: CombatTarget,
    damage: i32,
) -> i32 {
    if let CombatTarget::City(id) = target
        && let Some(city) = s.cities().get(id)
        && damage >= i32::from(city.hp)
        && s.players()
            .get(attacker)
            .is_some_and(|p| p.kind != PlayerKind::Major)
        && !crate::lifecycle::ownership::can_raze(s, city, attacker)
    {
        return i32::from(city.hp) - 1;
    }
    damage
}

pub(super) fn simulate(
    world: crate::World<'_>,
    plan: AttackPlan,
    mut roll: impl FnMut() -> i32,
) -> (CombatForecast, air::Exchange) {
    let r = world.rules;
    let s = world.state;
    let u = s.units().get(plan.attacker).unwrap();
    let site = defenses(world, plan.target);
    let melee = plan.mode == AttackMode::Melee;
    let attack = strength::unit_strength_q8(
        world,
        u.id,
        true,
        plan.mode,
        Some(plan.target),
        u.plot,
        plan.target_plot,
        strength::StrengthRole::Primary,
    );
    let mut defense = site.against(r, s, u.owner);
    if melee
        && s.board().crosses_river(u.plot, plan.target_plot)
        && !modifiers::has_ability(r, s, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
    {
        defense += 5 * 256;
    }
    let (bypass, wall_percent) =
        formations::siege_support(world, u, plan.target_plot, site.capacity, plan.mode);
    // The defender strikes first in close combat. Both district rolls are
    // taken even if there are no walls or the garrison has already fallen.
    let mut retaliation = if melee {
        damage::damage_q8(defense, attack, roll(), 100, 0)
    } else {
        0
    };
    let (mut damage, wall) = site.hits(attack, defense, bypass, wall_percent, roll);
    if melee {
        conquest::resolve_lethal(u.hp, site.hp, &mut retaliation, &mut damage);
    }
    // Combat computes XP from the lethal result before ChangeDamage
    // applies the protected-city floor.
    let captured = melee && i32::from(u.hp) > retaliation && damage >= i32::from(site.hp);
    let center = matches!(plan.target, CombatTarget::City(_));
    let damage = garrison_damage(s, u.owner, plan.target, damage);
    let attacker_xp = if melee || site.hp > 0 {
        experience(r, s, u.id, site.owner, captured && center)
    } else {
        0
    };
    (
        CombatForecast {
            capture: None,
            pillaged: captured && !center,
            attacker_strength: (attack + 128) >> 8,
            defender_strength: (defense + 128) >> 8,
            defender_damage: damage,
            attacker_damage: retaliation,
            wall_damage: wall,
        },
        air::Exchange {
            attacker_xp,
            ..Default::default()
        },
    )
}

/// Siege uses the domain of each approach. An embarked enemy can block
/// its own hex even though it does not exert a zone of control.
pub fn besieged(world: crate::World<'_>, id: DistrictId) -> bool {
    let r = world.rules;
    let s = world.state;
    let Some(d) = s.districts().get(id) else {
        return false;
    };
    let Some(c) = s.cities().get(d.city) else {
        return false;
    };
    let Some(owner) = s.players().get(c.owner) else {
        return false;
    };
    if owner.has_established_promotion(c.id, c6_rules::GovernorPromotion::DefenseLogistics) {
        return false;
    }
    let b = s.board();
    let occupied = |p| {
        world
            .runtime
            .units_at(p)
            .filter_map(|id| s.units().get(id))
            .any(|u| {
                let def = r.unit(u.kind);
                u.hp > 0
                    && def.is_combat()
                    && def.on_primary_layer()
                    && s.is_at_war(c.owner, u.owner)
                    && crate::visibility::sees_unit(r, s, owner, u)
            })
    };
    occupied(d.plot)
        || b.geometry().neighbors_raw(d.plot).into_iter().all(|p| {
            if p.is_none() {
                return true;
            }
            let domain = if b.is_navigable_water(p) {
                Domain::Sea
            } else if b.is_passable_land(p) {
                Domain::Land
            } else {
                return true;
            };
            occupied(p) || crate::movement::zoc::military(world, c.owner, domain, p)
        })
}
