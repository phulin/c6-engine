//! Army and fleet formation, adjacent siege support and damage allocation.
use crate::WorldMut;
use crate::state::{GameState, Unit};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{AttackMode, CompiledRules, MilitaryFormation, UnitClass};

#[derive(Clone, Copy, Debug)]
pub struct Merge {
    pub primary: UnitId,
    pub reinforcement: UnitId,
    pub formation: MilitaryFormation,
}

pub fn unlocked(
    rules: &CompiledRules,
    player: &crate::state::Player,
    domain: c6_rules::Domain,
    rank: MilitaryFormation,
) -> bool {
    use MilitaryFormation::*;
    if rank == Single || domain == c6_rules::Domain::Air {
        return false;
    }
    if let Some((special, unlock)) = rules
        .leader(player.leader)
        .and_then(|l| l.formation_unlocks)
        && special == domain
    {
        return player.has_civic(unlock[usize::from(rank == Army)]);
    }
    rules
        .civics
        .iter()
        .any(|c| c.unlocks_formation == Some(rank) && player.has_civic(c.kind))
}

/// Rules::Units checks the live issuer's air slots even with no aircraft.
fn eligible(rules: &CompiledRules, state: &GameState, u: &Unit) -> bool {
    rules.unit(u.kind).can_form_military_formation()
        && !super::air::carrier_capacity(rules, state, u.owner, u.id)
            .is_some_and(|(_, slots)| slots > 0)
}

/// Combat::Manager calls SetMilitaryFormation once after transfer, before
/// advancing the capturing unit. No second unit or movement is consumed.
pub(super) fn on_conquest(w: &mut WorldMut<'_>, id: UnitId) {
    let r = w.rules();
    use crate::modifiers::Evaluation;
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    let owner = u.owner;
    let rank = match u.formation {
        MilitaryFormation::Single => MilitaryFormation::Corps,
        MilitaryFormation::Corps => MilitaryFormation::Army,
        MilitaryFormation::Army => return,
    };
    if !Evaluation::for_player(r, s, owner).has_flag(c6_rules::RuleFlag::UpgradeFormationOnConquest)
        || u.movement.is_zero()
        || s.diplomacy().is_levied(id)
        || !eligible(r, s, u)
        || !unlocked(
            r,
            s.players().get(owner).unwrap(),
            r.unit(u.kind).domain,
            rank,
        )
    {
        return;
    }
    set_rank(w, id, rank);
}

/// SetMilitaryFormation fires synchronously on a rank change, including
/// restoration on a fresh unit. The rank signals have no levy exclusion.
pub(crate) fn set_rank(w: &mut WorldMut<'_>, id: UnitId, rank: MilitaryFormation) {
    let u = w.state().units().get(id).unwrap();
    if u.formation == rank {
        return;
    }
    let owner = u.owner;
    w.set_unit_formation(id, rank);
    if rank == MilitaryFormation::Single {
        return;
    }
    crate::progression::ages::military::formed(w, id);
    crate::progression::boosts::formations(w, owner, rank);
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
    // CanFormMilitaryFormation checks movement only for the issuer.
    if a.movement.is_zero() || state.board().geometry().distance(a.plot, b.plot) != 1 {
        return Err("formation requires a mobile issuer and an adjacent reinforcement");
    }
    let def = rules.unit(a.kind);
    if !eligible(rules, state, a) {
        return Err("unit cannot form a corps or fleet");
    }
    let formation = match (a.formation, b.formation) {
        (Single, Single) => Corps,
        (Corps, Single) | (Single, Corps) => Army,
        _ => return Err("formation too large"),
    };
    let player = state.players().get(actor).ok_or("unknown actor")?;
    if !unlocked(rules, player, def.domain, formation) {
        return Err("formation civic not unlocked");
    }
    Ok(Merge {
        primary,
        reinforcement,
        formation,
    })
}

/// Restore rank and experience before the first inherited promotion.
pub(crate) fn begin_merge(world: &mut WorldMut<'_>, plan: Merge) -> c6_core::BitMask192 {
    let rules = world.rules();
    let b = *world
        .state()
        .units()
        .get(plan.reinforcement)
        .expect("validated reinforcement");
    set_rank(world, plan.primary, plan.formation);
    {
        let def = rules.unit(world.unit(plan.primary).kind);
        if def.build_charges || def.flags.can_create_park {
            world.set_unit_charges(
                plan.primary,
                world.unit(plan.primary).charges.max(b.charges),
            );
        }
        world.set_unit_level(plan.primary, world.unit(plan.primary).level.max(b.level));
        world.set_unit_xp(plan.primary, world.unit(plan.primary).xp.max(b.xp));
        world.set_unit_hp(plan.primary, (world.unit(plan.primary).hp + b.hp + 1) / 2);
    };
    b.promotions
}

/// Inherited abilities only take effect after the last promotion, while
/// the second unit still supplies sight. FinishMoves preserves activity.
pub(crate) fn finish_merge(world: &mut WorldMut<'_>, plan: Merge) {
    let other = world.state().unit_grants(plan.reinforcement);
    world.merge_unit_training(plan.primary, other.training);
    // DelayedDestroy refreshes any survivors before removing the
    // reinforcement from the map. Its own movement is never spent.
    crate::movement::change_escort(world, plan.reinforcement, None);
    world
        .delay_unit_death(plan.reinforcement)
        .expect("validated reinforcement");
    crate::movement::finish_preserving_activity(world, plan.primary);
}

/// Which adjacent support abilities the operating walls still admit.
#[derive(Clone, Copy, Debug)]
pub struct SiegeSupport {
    pub ram: bool,
    pub tower: bool,
}

impl SiegeSupport {
    pub(super) fn for_city(
        rules: &CompiledRules,
        state: &GameState,
        city: &crate::state::City,
    ) -> Self {
        let open = crate::economy::defenses::urban(rules, state, city) == 0;
        let mut support = Self {
            ram: open,
            tower: open,
        };
        for i in city.buildings.iter_ones() {
            let b = &rules.buildings[i];
            if city.has_operating_building(b.kind) {
                support.ram &= !b.prevents_ram;
                support.tower &= !b.prevents_tower;
            }
        }
        support
    }

    pub fn allows(self, flags: c6_rules::UnitFlags) -> bool {
        self.ram && flags.ram || self.tower && flags.siege_tower
    }
}

/// A tower bypasses mitigation of the garrison hit. Wall damage still
/// resolves separately, including the battering ram's full-strength hit.
pub(super) fn siege_support(
    world: crate::World<'_>,
    attacker: &Unit,
    plot: PlotId,
    capacity: i16,
    mode: AttackMode,
) -> (bool, i32) {
    let rules = world.rules();
    let state = world.state;
    match mode {
        AttackMode::Bombard => return (false, 100),
        AttackMode::Ranged => {
            return (
                false,
                if crate::modifiers::has_ability(
                    rules,
                    state,
                    attacker,
                    c6_rules::RuleFlag::IgnoreRangedDistrictPenalty,
                ) {
                    100
                } else {
                    50
                },
            );
        }
        AttackMode::Theological => unreachable!(),
        AttackMode::Melee => {}
    }
    if matches!(
        rules.unit(attacker.kind).promotion_class,
        UnitClass::LightCavalry | UnitClass::HeavyCavalry
    ) && let Some(player) = state.players().get(attacker.owner)
        && player.leader == Some(c6_rules::Leader::BasilII)
        && let Some(city) = state
            .board()
            .district(plot)
            .and_then(|id| state.districts().get(id))
            .and_then(|d| state.cities().get(d.city))
        && city.majority_religion() == player.religion
    {
        return (false, 100);
    }
    if capacity <= 0
        || !matches!(
            rules.unit(attacker.kind).promotion_class,
            UnitClass::Melee | UnitClass::AntiCavalry
        )
    {
        return (false, 15);
    }
    let mut percent = if state.has_city_state_bonus(attacker.owner, c6_rules::CityState::Akkad) {
        100
    } else {
        15
    };
    let city = state
        .districts()
        .get(state.board().district(plot).unwrap())
        .unwrap()
        .city;
    let c = state.cities().get(city).unwrap();
    let SiegeSupport { ram, tower } = SiegeSupport::for_city(rules, state, c);
    if !ram && !tower {
        return (false, percent);
    }
    let mut bypass = false;

    for p in state
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        for u in world
            .state
            .units_at(p)
            .filter_map(|id| state.units().get(id))
        {
            if u.owner != attacker.owner || u.hp <= 0 {
                continue;
            }
            let flags = rules.unit(u.kind).flags;
            bypass |= tower && flags.siege_tower;
            if ram && flags.ram {
                percent = 100;
            }
        }
    }
    (bypass, percent)
}
