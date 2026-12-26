//! City ownership changes shared by combat, liberation and loyalty rebellions.
use crate::{diplomacy::loyalty::Rebellion, economy, movement};
use c6_core::{CityId, PlayerId, PlotId};
use c6_rules::{CompiledRules, Domain, StockIds};
use c6_state::{GameState, Player, PlayerKind, StandingOrder, WorldMut};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureDisposition {
    Keep,
    Raze,
    Liberate,
    Reject,
}

// Older saves only tracked the immediate predecessor in PendingCapture.
fn predecessor(s: &GameState, city: &c6_state::City) -> PlayerId {
    city.owner_before_occupation
        .or_else(|| {
            s.pending_capture()
                .filter(|p| p.city == city.id)
                .map(|p| p.previous_owner)
        })
        .unwrap_or(city.owner)
}

/// Standard XP2 Rules::Players::CanRaze. During damage resolution the
/// alliances belong to the defending owner. After conquest they belong to
/// the new owner. The occupation predecessor can differ from the founder.
pub(crate) fn can_raze(s: &GameState, city: &c6_state::City, conqueror: PlayerId) -> bool {
    let previous = predecessor(s, city);
    let original = city.original_owner;
    let allied = |id| s.diplomacy().get(city.owner, id).alliance;
    original != conqueror
        && previous != conqueror
        && !(city.is_original_capital
            && s.players()
                .get(original)
                .is_some_and(|p| p.kind == PlayerKind::Major))
        && !allied(original)
        && !allied(previous)
}

pub(crate) fn reset_occupation(w: &mut WorldMut<'_>, former: PlayerId, occupier: Option<PlayerId>) {
    for i in 0..w.state().cities().slot_count() {
        let id = CityId::new(i as u32);
        if let Some(c) = w.state().cities().get(id)
            && c.occupied
            && c.owner_before_occupation == Some(former)
            && occupier.is_none_or(|p| p == c.owner)
        {
            w.edit_city(id, |c| c.occupied = false);
        }
    }
}

pub fn validate_disposition(
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    choice: CaptureDisposition,
) -> Result<(), &'static str> {
    let pending = state.pending_capture().ok_or("no capture pending")?;
    let c = state.cities().get(city).ok_or("unknown city")?;
    if city != pending.city || actor != c.owner {
        return Err("not your pending capture");
    }
    if c.identity.rebelled_from.is_some() {
        return match choice {
            CaptureDisposition::Keep => Ok(()),
            CaptureDisposition::Reject
                if state.players().slot_count() < 64
                    || state
                        .players()
                        .iter()
                        .any(|(_, p)| p.kind == PlayerKind::FreeCities) =>
            {
                Ok(())
            }
            _ => Err("cannot resolve cultural accession this way"),
        };
    }
    let founder = state
        .players()
        .get(c.original_owner)
        .ok_or("unknown founder")?;
    match choice {
        CaptureDisposition::Reject => Err("only a cultural accession can be rejected"),
        CaptureDisposition::Keep => Ok(()),
        CaptureDisposition::Raze => {
            if !can_raze(state, c, actor) {
                return Err("protected city");
            }
            Ok(())
        }
        CaptureDisposition::Liberate => {
            if c.original_owner == actor
                || c.original_owner == pending.previous_owner
                || !matches!(founder.kind, PlayerKind::Major | PlayerKind::CityState)
                || state.is_at_war(actor, c.original_owner)
            {
                return Err("cannot liberate to founder");
            }
            Ok(())
        }
    }
}

pub(crate) fn transfer(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
    loyalty: i16,
) {
    world.edit_city(city, |c| c.identity = Default::default());
    transfer_with_identity(rules, world, city, recipient, loyalty);
}

fn transfer_with_identity(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    recipient: PlayerId,
    loyalty: i16,
) {
    let old = world.state().cities().get(city).unwrap().owner;
    let old_capital = world.state().players().get(recipient).unwrap().capital;
    world.transfer_city(city, recipient);
    crate::traits::acquired(rules, world, recipient, city);
    world.edit_city(city, |c| {
        c.loyalty = loyalty;
        c.power_supplied = 0;
        c.queue.clear();
        c.production_overflow = 0;
    });
    // Palaces follow capitals. Recapturing a founding capital can also move
    // the recipient's palace back from a provisional seat.
    if let Some(palace) = rules.buildings.iter().find(|b| b.palace).map(|b| b.kind) {
        for id in [city, old_capital] {
            if let Some(c) = world.state().cities().get(id)
                && c.has_building(palace)
                && world.state().players().get(c.owner).unwrap().capital != id
            {
                world.edit_city(id, |c| {
                    c.buildings.remove(palace.index());
                    c.pillaged_buildings.remove(palace.index());
                });
            }
        }
        for owner in [old, recipient] {
            let p = world.state().players().get(owner).unwrap();
            if let Some(cap) = world.state().cities().get(p.capital) {
                if matches!(p.kind, PlayerKind::Major | PlayerKind::CityState) {
                    if !cap.has_building(palace) {
                        world.add_city_building(p.capital, palace);
                    }
                } else if cap.has_building(palace) {
                    world.edit_city(p.capital, |c| {
                        c.buildings.remove(palace.index());
                    });
                }
            }
        }
    }
}

// Displace the former garrison to the nearest legal tile, breaking ties by plot ID.
// Read authoritative positions since prior expulsions may not yet be spatially synced.
fn evacuate_center(rules: &CompiledRules, world: &mut WorldMut<'_>, city: CityId) {
    let c = world.state().cities().get(city).unwrap();
    let center = c.plot;
    let displaced: Vec<_> = world
        .state()
        .units()
        .iter()
        .filter(|(_, u)| u.plot == center && u.owner != c.owner)
        .map(|(id, _)| id)
        .collect();
    for uid in displaced {
        let state = world.state();
        let unit = state.units().get(uid).unwrap();
        let def = rules.unit(unit.kind);
        let board = state.board();
        let dest = (0..board.plot_count())
            .map(|i| PlotId::new(i as u32))
            .filter(|&plot| {
                if plot == center
                    || !movement::can_enter_territory(state, unit.owner, board.owner(plot))
                    || state
                        .city_at_plot(plot)
                        .is_some_and(|(_, c)| c.owner != unit.owner)
                {
                    return false;
                }
                match def.domain {
                    Domain::Land if !board.is_passable_land(plot) => return false,
                    Domain::Sea
                        if !board.terrain(plot).is_water()
                            || board.feature(plot) == c6_rules::Feature::Ice =>
                    {
                        return false;
                    }
                    Domain::Air if state.city_at_plot(plot).is_none() => return false,
                    _ => {}
                }
                !state.units().iter().any(|(_, other)| {
                    other.plot == plot
                        && (state.is_at_war(unit.owner, other.owner)
                            || rules.unit(other.kind).formation == def.formation)
                })
            })
            .min_by_key(|&plot| board.geometry().distance(center, plot));
        if let Some(plot) = dest {
            world.move_unit(uid, plot);
            world.edit_unit(uid, |u| {
                u.embarked = false;
                u.fortified_turns = 0;
                u.standing_order = StandingOrder::None;
            });
        } else {
            world.remove_unit(uid);
        }
    }
}

pub(crate) fn resolve(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    city: CityId,
    choice: CaptureDisposition,
) {
    let actor = world.state().active_player();
    let cultural = world
        .state()
        .cities()
        .get(city)
        .is_some_and(|c| c.identity.rebelled_from.is_some());
    match choice {
        CaptureDisposition::Reject => {
            if let Some(free) = free_player(rules, ids, world) {
                world.edit_city(city, |c| {
                    c.identity.rejected.insert(actor.index());
                    c.identity.accumulated.retain(|&(id, _)| id != actor);
                });
                change_allegiance(rules, world, city, free);
            }
        }
        CaptureDisposition::Keep if cultural => {
            world.edit_city(city, |c| c.identity.rebelled_from = None)
        }
        CaptureDisposition::Keep => {
            let s = world.state();
            if let Some(c) = s.cities().get(city) {
                let previous = predecessor(s, c);
                let occupied = s
                    .players()
                    .get(previous)
                    .is_some_and(|p| p.alive && p.kind != PlayerKind::FreeCities)
                    && s.is_at_war(c.owner, previous);
                world.edit_city(city, |c| {
                    c.owner_before_occupation = Some(previous);
                    c.occupied = occupied;
                });
            }
        }
        CaptureDisposition::Raze => {
            world.remove_city(city);
        }
        CaptureDisposition::Liberate => {
            let c = world.state().cities().get(city).unwrap();
            let (actor, founder) = (c.owner, c.original_owner);
            transfer(rules, world, city, founder, 100);
            world.edit_city(city, |c| c.identity.liberator = Some(actor));
            world.set_met(actor, founder);
            evacuate_center(rules, world, city);
            economy::reassign_citizens(rules, world, city);
        }
    }
    world.set_pending_capture(None);
    queue_accession(world, actor);
}

/// Cultural transfers can happen during another player's activation.
/// Present the decisions in city order when the recipient gets control.
pub(crate) fn queue_accession(world: &mut WorldMut<'_>, actor: PlayerId) {
    let state = world.state();
    if state.pending_capture().is_some() {
        return;
    }
    let Some(p) = state.players().get(actor) else {
        return;
    };
    if let Some(pending) = p.cities.iter().find_map(|&city| {
        let previous_owner = state.cities().get(city)?.identity.rebelled_from?;
        Some(c6_state::PendingCapture {
            city,
            previous_owner,
        })
    }) {
        world.set_pending_capture(Some(pending));
    }
}

fn free_player(rules: &CompiledRules, ids: StockIds, world: &mut WorldMut<'_>) -> Option<PlayerId> {
    let state = world.state();
    let existing = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::FreeCities)
        .map(|(id, _)| id);
    let free = match existing {
        Some(id) => id,
        None if state.players().slot_count() >= 64 => return None,
        None => world.add_player(Player::new(
            PlayerId::NONE,
            "Free Cities".into(),
            PlayerKind::FreeCities,
            state.board().plot_count(),
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        )),
    };

    for i in 0..world.state().players().slot_count() {
        let other = PlayerId::new(i as u32);
        if other != free
            && world
                .state()
                .players()
                .get(other)
                .is_some_and(|p| p.alive && p.kind != PlayerKind::Barbarian)
        {
            world.set_met(other, free);
        }
    }
    Some(free)
}

fn change_allegiance(rules: &CompiledRules, world: &mut WorldMut<'_>, city: CityId, to: PlayerId) {
    transfer_with_identity(rules, world, city, to, 100);
    evacuate_center(rules, world, city);
    economy::reassign_citizens(rules, world, city);
}

pub(crate) fn rebel(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    city: CityId,
    target: Rebellion,
) -> Option<PlayerId> {
    let previous = world.state().cities().get(city)?.owner;
    let recipient = match target {
        Rebellion::Free => free_player(rules, ids, world)?,
        Rebellion::Join(player) => player,
    };
    change_allegiance(rules, world, city, recipient);
    if matches!(target, Rebellion::Join(_)) {
        world.edit_city(city, |c| c.identity.rebelled_from = Some(previous));
    }
    Some(recipient)
}
