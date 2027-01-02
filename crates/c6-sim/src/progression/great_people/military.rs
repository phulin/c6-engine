//! Active commanders and effects attached to a particular military unit.
use crate::WorldMut;
use crate::state::{GameState, Unit};
use crate::{economy, modifiers, world};
use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{AbilityTags, Era, GreatPersonClass as Class};

// A General or Admiral commands its own era and the next one. Recipients
// of the same domain and era share the list, including newly created units.
#[derive(Clone, Copy)]
pub(crate) struct CommandGroup(usize);

const ERAS: usize = Era::Future as usize + 1;

impl CommandGroup {
    fn new(owner: PlayerId, naval: bool, era: usize) -> Option<Self> {
        if era >= ERAS {
            return None;
        }
        Some(Self((owner.index() * 2 + usize::from(naval)) * ERAS + era))
    }

    pub(crate) fn for_unit(s: &GameState, u: &Unit) -> Option<Self> {
        let r = s.rules();
        let def = r.unit(u.kind);
        let tags = def.flags.ability_tags;
        let naval = if tags.matches(AbilityTags::GENERAL) {
            false
        } else if tags.matches(AbilityTags::ADMIRAL) {
            true
        } else {
            return None;
        };
        Self::new(
            u.owner,
            naval,
            crate::combat::unit_era(s, u.owner, def) as usize,
        )
    }
}

#[derive(Default, Clone)]
pub(crate) struct Commanders(Vec<Vec<(UnitId, bool)>>);

#[derive(Clone, Copy)]
pub(crate) enum Bonus {
    Strength,
    Movement,
}

impl Commanders {
    pub(crate) fn add(&mut self, past: crate::state::great_people::Past) {
        let Some((owner, id)) = past.recipient else {
            return;
        };
        let Some(person) = past.person.definition() else {
            return;
        };
        let naval = match person.class {
            Class::General | Class::Comandante => false,
            Class::Admiral => true,
            _ => return,
        };
        // XP2's Information-era sea grant supplies ModifierId instead of
        // AbilityType. Only Clancy Fernando's strength effect attaches.
        let movement = person.class != Class::Comandante && person.key != "clancy_fernando";
        let eras = if person.class == Class::Comandante {
            0..ERAS
        } else {
            person.era as usize..(person.era as usize + 2).min(Era::Future as usize)
        };
        for era in eras {
            if let Some(CommandGroup(key)) = CommandGroup::new(owner, naval, era) {
                if self.0.len() <= key {
                    self.0.resize_with(key + 1, Vec::new);
                }
                self.0[key].push((id, movement));
            }
        }
    }

    pub(crate) fn remove(&mut self, owner: PlayerId, id: UnitId) {
        let stride = 2 * ERAS;
        for group in self.0.iter_mut().skip(owner.index() * stride).take(stride) {
            group.retain(|&(source, _)| source != id);
        }
    }
}

/// A commander in the escort pair travels with the projected position.
/// A stationary source contributes only within its two-tile radius.
pub(crate) fn commanders<'a>(
    s: &'a GameState,
    u: &Unit,
    observer: Option<PlayerId>,
    bonus: Bonus,
) -> impl Iterator<Item = (PlotId, bool, bool)> + 'a {
    let d = s.derived();
    let group = match d.effects.unit(u.id) {
        Some(effects) => effects.command,
        None => CommandGroup::for_unit(s, u),
    };
    let sources = group.and_then(|group| d.commanders.0.get(group.0));
    let viewer = observer
        .filter(|&id| id != u.owner)
        .and_then(|id| s.players().get(id));
    let escort = u.escort;
    sources
        .into_iter()
        .flatten()
        .filter_map(move |&(id, movement)| {
            if !movement && matches!(bonus, Bonus::Movement) {
                return None;
            }
            let source = s.units().get(id)?;
            viewer
                .is_none_or(|p| crate::visibility::sees_unit(s, p, source))
                .then_some((
                    source.plot,
                    escort.is_some() && escort == source.escort,
                    source.kind == c6_core::UnitKind::ComandanteGeneral,
                ))
        })
}

pub(crate) fn commanded(s: &GameState, u: &Unit, plot: PlotId) -> Option<Class> {
    let (regular, comandante) = commanded_from(s, u, plot, None, Bonus::Strength);
    if regular {
        Some(if s.rules().unit(u.kind).domain == c6_rules::Domain::Sea {
            Class::Admiral
        } else {
            Class::General
        })
    } else {
        comandante.then_some(Class::Comandante)
    }
}

/// A partial placement may leave even a linked commander behind. Only
/// projection to a different stop reunites the formation.
pub(crate) fn commanded_from(
    s: &GameState,
    u: &Unit,
    plot: PlotId,
    observer: Option<PlayerId>,
    bonus: Bonus,
) -> (bool, bool) {
    let mut regular = false;
    let mut comandante = false;
    for (p, linked, special) in commanders(s, u, observer, bonus) {
        if (linked && s.units().get(u.id).is_some_and(|live| live.plot != plot))
            || s.board().geometry().distance(p, plot) <= 2
        {
            regular |= !special;
            comandante |= special;
        }
    }
    (regular, comandante)
}

pub(super) fn barbarians<'a>(
    state: &'a crate::state::GameState,
    plot: PlotId,
) -> impl Iterator<Item = &'a Unit> {
    state
        .board()
        .geometry()
        .in_radius(plot, 1)
        .flat_map(move |(p, _)| state.units_at(p))
        .filter_map(move |id| state.units().get(id))
        .filter(move |u| {
            state.rules().unit(u.kind).on_primary_layer()
                && modifiers::is_barbarian_player(state, u.owner)
        })
}

pub(super) fn convert(w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId) {
    // ChangeOwner recreates the unit and discards orders and tribal assignments.
    let ids: Vec<_> = barbarians(w.state(), plot).map(|u| u.id).collect();
    for id in ids {
        crate::movement::ownership::change(
            w,
            id,
            owner,
            crate::movement::ownership::Source::GreatPerson,
        );
    }
}

pub(super) fn reinforce(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: PlotId,
    kind: c6_core::UnitKind,
    promote: bool,
) {
    let player = w.state().players().get(owner).unwrap();
    let def = w.rules().unit(player.unit_replacement(w.rules(), kind));
    // InitUnit keeps the new roster entry if Placement::Set fails. A
    // general can stand in a hostile city where his combat unit cannot.
    let mut unit = world::fresh_unit(w.state(), owner, def.kind, plot, None);
    let new = w.spawn_unplaced(unit);
    unit.id = new;
    let placed = crate::movement::placement::valid_at(w.state(), &unit, plot);
    if placed {
        w.place_recruit(new, plot, false);
    }
    // GrantUnitWithExperience exhausts the new unit before placement
    // (Windows 54, Themistocles activation 332197, FinishMoves 332203).
    crate::movement::finish_unit_moves(w, new);
    crate::progression::unit_created(w, new);
    let embarked = placed
        && def.domain == c6_rules::Domain::Land
        && w.state().board().is_navigable_water(plot);
    if promote {
        w.set_unit_xp(new, w.unit(new).xp_for_next_level());
    }
    if embarked {
        w.embark_before_move_sync(new);
    }
    crate::combat::history::trained(w, new);
    economy::construction::record_training(w, owner, def.kind);
}

/// Hanno's CreateUnit uses the capital as the training city and the
/// admiral's position as the fallback spawn location.
pub(super) fn grant_ship(w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId, movement: i32) {
    let r = w.rules();
    let p = w.state().players().get(owner).unwrap();
    let ships = r.units.iter().filter(|d| {
        d.promotion_class == c6_rules::UnitClass::NavalMelee
            && economy::construction::trainable_unit_type(r, p, d.kind)
    });
    let Some(ship) = ships
        .clone()
        .filter(|d| p.has_unit_prerequisites(d))
        .max_by_key(|d| (d.melee.max(d.ranged), d.collection_index))
        .or_else(|| ships.min_by_key(|d| (d.melee.max(d.ranged), d.collection_index)))
    else {
        return;
    };
    let capital = p.capital;
    if let Some(id) = economy::construction::grant_at_origin(
        w,
        capital,
        ship.kind,
        Some(plot),
        c6_rules::MilitaryFormation::Single,
    ) {
        w.add_unit_sea_movement(id, movement);
    }
}

pub(super) fn reinforce_districts(
    w: &mut WorldMut<'_>,

    owner: PlayerId,
    city: c6_core::CityId,
    base: c6_core::UnitKind,
) {
    let r = w.rules();
    let s = w.state();
    let kind = s.players().get(owner).unwrap().unit_replacement(r, base);
    let districts = s.cities().get(city).unwrap().districts.clone();
    for id in districts {
        let s = w.state();
        let Some(d) = s.districts().get(id) else {
            continue;
        };
        // IgnoreDefensible uses the current district defenses. A pillaged
        // Encampment is eligible, but even a based aircraft counts as a garrison.
        if !d.completed
            || r.district(d.kind).role == c6_rules::DistrictRole::Center
            || (d.max_hp > 0 && !d.pillaged)
            || crate::combat::garrison(w.state(), d.plot, true).is_some()
        {
            continue;
        }
        let plot = d.plot;
        let unit = world::spawn_unit(w, owner, kind, plot, None);
        // InitUnit finishes moves before placement. A submerged district
        // can still have a land domain (Windows 52, T444).
        crate::movement::finish_unit_moves(w, unit);
        if w.state().board().is_navigable_water(plot)
            && !w.state().board().submerged_land_domain.contains(plot.index())
            && crate::movement::can_embark(w.state(), unit)
        {
            w.embark_before_move_sync(unit);
        }
        crate::progression::unit_created(w, unit);
        crate::combat::history::trained(w, unit);
        economy::construction::record_training(w, owner, kind);
    }
}

pub(super) fn nearby(s: &GameState, plot: PlotId) -> impl Iterator<Item = &Unit> {
    s.board()
        .geometry()
        .in_radius(plot, 2)
        .flat_map(move |(p, _)| s.units_at(p))
        .filter_map(move |id| s.units().get(id))
}

pub(super) fn area_effect(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: PlotId,
    effect: c6_rules::great_people::actions::Effect,
) {
    use c6_rules::great_people::actions::Effect::*;
    let targets: Vec<_> = nearby(w.state(), plot)
        .filter(|u| {
            let def = w.rules().unit(u.kind);
            match effect {
                HealLlaneros => u.owner == owner && u.kind == c6_core::UnitKind::ColombianLlanero,
                DamageEnemies => u.plot != plot && w.state().is_at_war(owner, u.owner),
                TrainNearby(t) => {
                    u.owner == owner && def.domain == c6_rules::Domain::Land && t.accepts(def)
                }
                ResetNearby => u.owner == owner && def.domain == c6_rules::Domain::Land,
                _ => unreachable!(),
            }
        })
        .map(|u| u.id)
        .collect();
    for id in targets {
        match effect {
            HealLlaneros => w.set_unit_hp(id, Unit::MAX_HP),
            DamageEnemies => {
                if w.damage_unit(id, 30) <= 0 {
                    w.delay_unit_death(id);
                }
            }
            TrainNearby(t) => w.add_unit_training(id, t),
            ResetNearby => {
                w.reset_unit_movement(id);
                w.set_unit_attacks_remaining(
                    id,
                    crate::combat::attacks_per_turn(w.state(), w.unit(id)),
                );
            }
            _ => unreachable!(),
        }
    }
}
