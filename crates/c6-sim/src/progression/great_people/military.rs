//! Active commanders and effects attached to a particular military unit.
use crate::{GameEvent, SimRuntime, economy, modifiers, progression, world};
use c6_core::{MovementPoints, PlayerId, PlotId};
use c6_rules::{
    CompiledRules, Era, GreatPersonClass as Class, UnitClass, great_people::actions::Reinforcement,
};
use c6_state::{GameState, Unit, WorldMut};

/// A commander in the escort pair travels with the projected position.
/// A stationary source contributes only within its two-tile radius.
pub(crate) fn commanders<'a>(
    r: &CompiledRules,
    s: &'a GameState,
    u: &Unit,
) -> impl Iterator<Item = Option<PlotId>> + 'a {
    use UnitClass::*;
    let def = r.unit(u.kind);
    let class = match def.promotion_class {
        Recon | Melee | Ranged | AntiCavalry | LightCavalry | HeavyCavalry | Siege | Monk
        | Nihang => Some(Class::General),
        NavalMelee | NavalRanged | NavalRaider | NavalCarrier => Some(Class::Admiral),
        _ => None,
    };
    let era = crate::combat::unit_era(s, u.owner, def);
    let (owner, escort) = (u.owner, u.escort);
    let sources = if class.is_none() || matches!(era, Era::Ancient | Era::Future) {
        &[][..]
    } else {
        &s.great_people().past[..]
    };
    sources.iter().filter_map(move |record| {
        let (recipient, id) = record.recipient?;
        if recipient != owner {
            return None;
        }
        let source = s.units().get(id)?;
        let person = record.person.definition()?;
        (source.owner == owner
            && Some(person.class) == class
            && (era as u8).wrapping_sub(person.era as u8) <= 1)
            .then_some((escort.is_none() || escort != source.escort).then_some(source.plot))
    })
}

pub(crate) fn commanded(r: &CompiledRules, s: &GameState, u: &Unit, plot: PlotId) -> bool {
    commanders(r, s, u).any(|p| p.is_none_or(|p| s.board().geometry().distance(p, plot) <= 2))
}

pub(super) fn barbarians<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    rt: &'a SimRuntime,
    plot: PlotId,
) -> impl Iterator<Item = &'a Unit> {
    s.board()
        .geometry()
        .in_radius(plot, 1)
        .flat_map(move |(p, _)| rt.units_at(p))
        .filter_map(move |id| s.units().get(id))
        .filter(move |u| {
            r.unit(u.kind).on_primary_layer() && modifiers::is_barbarian_player(s, u.owner)
        })
}

pub(super) fn convert(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    owner: PlayerId,
    plot: PlotId,
) {
    // ChangeOwner recreates the unit and discards orders and tribal assignments.
    let ids: Vec<_> = barbarians(r, w.state(), rt, plot).map(|u| u.id).collect();
    for id in ids {
        let Some(old) = w.remove_unit(id) else {
            continue;
        };
        let new = world::spawn_unit(r, w, owner, old.kind, old.plot, None);
        w.edit_unit(new, |u| {
            u.hp = old.hp;
            u.formation = old.formation;
            u.level = old.level;
            u.xp = old.xp;
            u.promotions = old.promotions;
            if old.charges > 0 {
                u.charges = old.charges
            }
            u.embarked = old.embarked;
            u.movement = MovementPoints::ZERO;
            u.acted_this_turn = true;
        });
        crate::progression::boosts::unit_created(r, w, owner, old.kind);
    }
}

pub(super) fn reinforce(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: PlotId,
    kind: Reinforcement,
    promote: bool,
) {
    let player = w.state().players().get(owner).unwrap();
    let Some(def) = r
        .units
        .iter()
        .filter(|d| {
            d.reinforcement == Some(kind)
                && (!d.flags.unique || player.unique_units.contains(d.kind.index()))
        })
        .max_by_key(|d| d.flags.unique)
    else {
        return;
    };
    let new = world::spawn_unit(r, w, owner, def.kind, plot, None);
    crate::progression::boosts::unit_created(r, w, owner, def.kind);
    let embarked =
        def.domain == c6_rules::Domain::Land && w.state().board().is_navigable_water(plot);
    w.edit_unit(new, |u| {
        if promote {
            u.xp = u.xp_for_next_level();
        }
        u.embarked = embarked;
    });
    economy::construction::record_training(r, w, owner, def.kind);
}

pub(super) fn technologies(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    n: u8,
    events: &mut Vec<GameEvent>,
) {
    // XP2 builds one weighted list before the first award.
    let mut choices: Vec<_> = r
        .techs
        .iter()
        .filter(|d| {
            !w.state().players().get(actor).unwrap().has_tech(d.kind)
                && progression::can_research_tech(r, w.state(), actor, d.kind)
        })
        .collect();
    choices.sort_unstable_by_key(|d| d.collection_index);
    for _ in 0..choices.len().min(usize::from(n)) {
        let i = w.gameplay_rng().draw_index(choices.len());
        let tech = choices.remove(i).kind;
        progression::grant_technology(r, w, actor, tech);
        events.push(GameEvent::TechCompleted {
            player: actor,
            tech,
        });
    }
}
