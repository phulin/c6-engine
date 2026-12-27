//! Active commanders and effects attached to a particular military unit.
use crate::{SimRuntime, economy, modifiers, world};
use c6_core::{PlayerId, PlotId};
use c6_rules::{
    CompiledRules, Era, GreatPersonClass as Class, UnitClass, great_people::actions::Reinforcement,
};
use c6_state::{GameState, Unit, WorldMut};

/// A commander in the escort pair travels with the projected position.
/// A stationary source contributes only within its two-tile radius.
pub(crate) fn commanders<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &Unit,
    observer: Option<PlayerId>,
) -> impl Iterator<Item = (PlotId, bool)> + 'a {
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
            .then_some((source.plot, escort.is_some() && escort == source.escort))
            .filter(|_| {
                observer
                    .and_then(|id| s.players().get(id))
                    .is_none_or(|p| p.id == owner || crate::visibility::sees_unit(r, s, p, source))
            })
    })
}

pub(crate) fn commanded(r: &CompiledRules, s: &GameState, u: &Unit, plot: PlotId) -> bool {
    commanded_from(r, s, u, plot, None)
}

/// A partial placement may leave even a linked commander behind. Only
/// projection to a different stop reunites the formation.
pub(crate) fn commanded_from(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> bool {
    commanders(r, s, u, observer).any(|(p, linked)| {
        (linked && s.units().get(u.id).is_some_and(|live| live.plot != plot))
            || s.board().geometry().distance(p, plot) <= 2
    })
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
        crate::movement::ownership::change(
            r,
            w,
            id,
            owner,
            crate::movement::ownership::Source::GreatPerson,
        );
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
    crate::progression::unit_created(r, w, new);
    let embarked =
        def.domain == c6_rules::Domain::Land && w.state().board().is_navigable_water(plot);
    w.edit_unit(new, |u| {
        if promote {
            u.xp = u.xp_for_next_level();
        }
        u.embarked = embarked;
    });
    crate::combat::history::trained(r, w, new);
    economy::construction::record_training(r, w, owner, def.kind);
}
