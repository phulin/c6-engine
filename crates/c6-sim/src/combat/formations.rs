//! Army and fleet formation, adjacent siege support and damage allocation.
use crate::SimRuntime;
use c6_core::{EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, FormationClass, MilitaryFormation, UnitClass};
use c6_state::{City, GameState, StandingOrder, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub struct Merge {
    pub primary: UnitId,
    pub reinforcement: UnitId,
    pub formation: MilitaryFormation,
}

pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    primary: UnitId,
    reinforcement: UnitId,
) -> Result<Merge, &'static str> {
    use MilitaryFormation::*;
    let a = state.units().get(primary).ok_or("unknown primary unit")?;
    let b = state
        .units()
        .get(reinforcement)
        .ok_or("unknown reinforcement")?;
    if a.owner != actor || b.owner != actor || a.kind != b.kind || primary == reinforcement {
        return Err("formation requires two owned units of the same type");
    }
    if state.diplomacy().is_levied(primary) || state.diplomacy().is_levied(reinforcement) {
        return Err("levied troops cannot merge");
    }
    if a.embarked
        || b.embarked
        || a.movement.is_zero()
        || b.movement.is_zero()
        || state.board().geometry().distance(a.plot, b.plot) != 1
    {
        return Err("formation requires adjacent, mobile, unembarked units");
    }
    let def = rules.unit(a.kind);
    if !def.is_combat()
        || !matches!(
            def.formation,
            FormationClass::LandCombat | FormationClass::Naval
        )
        || def.promotion_class == UnitClass::GiantDeathRobot
    {
        return Err("unit cannot form a corps or fleet");
    }
    let formation = match (a.formation, b.formation) {
        (Single, Single) => Corps,
        (Corps, Single) | (Single, Corps) => Army,
        _ => return Err("formation too large"),
    };
    let player = state.players().get(actor).ok_or("unknown actor")?;
    if !rules
        .civics
        .iter()
        .any(|c| c.unlocks_formation == Some(formation) && player.has_civic(c.kind))
    {
        return Err("formation civic not unlocked");
    }
    Ok(Merge {
        primary,
        reinforcement,
        formation,
    })
}

pub(crate) fn apply(world: &mut WorldMut<'_>, plan: Merge) {
    let b = world
        .remove_unit(plan.reinforcement)
        .expect("validated reinforcement");
    world.edit_unit(plan.primary, |a| {
        a.formation = plan.formation;
        a.promotions.union_with(&b.promotions);
        a.level = a.level.max(b.level);
        a.xp = a.xp.max(b.xp);
        a.hp = (a.hp + b.hp + 1) / 2;
        a.movement = MovementPoints::ZERO;
        a.attacks_remaining = 0;
        a.acted_this_turn = true;
        a.fortified_turns = 0;
        a.standing_order = StandingOrder::None;
    });
}

/// Siege towers let adjacent melee and anti-cavalry troops strike the garrison
/// directly. A ram only restores full damage against the first layer of walls.
pub(super) fn siege_damage(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    attacker: &Unit,
    city: &City,
    mode: AttackMode,
    raw: i32,
) -> (i32, i32) {
    if city.outer_hp <= 0 || city.outer_max_hp <= 0 {
        return (raw, 0);
    }
    let mut wall_pct = match mode {
        AttackMode::Melee => 15,
        AttackMode::Ranged => 50,
        AttackMode::Bombard => 100,
        AttackMode::Theological => unreachable!("theological combat only targets units"),
    };
    if mode == AttackMode::Melee
        && city.outer_max_hp <= 200
        && matches!(
            rules.unit(attacker.kind).class,
            UnitClass::Melee | UnitClass::AntiCavalry
        )
    {
        for plot in state
            .board()
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            for id in runtime.units_at(plot) {
                let Some(support) = state.units().get(id) else {
                    continue;
                };
                if support.owner != attacker.owner || support.embarked || support.hp <= 0 {
                    continue;
                }
                let flags = rules.unit(support.kind).flags;
                if flags.siege_tower {
                    return (raw, 0);
                }
                if flags.ram && city.outer_max_hp <= 100 {
                    wall_pct = 100;
                }
            }
        }
    }
    let wall = (raw * wall_pct / 100).max(1);
    let garrison = raw * (city.outer_max_hp - city.outer_hp) as i32 / city.outer_max_hp as i32;
    (garrison.max(1), wall)
}
