//! XP2 melee overkill, city-center destruction and transfer.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{City, GameState, PendingCapture, PlayerKind};
use crate::{CaptureDisposition, WorldMut};
use crate::{economy, lifecycle::ownership};
use c6_core::{CityId, PlayerId, UnitId};

/// Compare overkill before applying the non-major raze protection.
/// A tie favors the attacker.
pub(super) fn resolve_lethal(
    attack_hp: i16,
    defense_hp: i16,
    retaliation: &mut i32,
    damage: &mut i32,
) {
    let a = *retaliation - i32::from(attack_hp);
    let d = *damage - i32::from(defense_hp);
    if a >= 0 && d >= 0 {
        if a > d {
            *damage = i32::from(defense_hp) - 1;
        } else {
            *retaliation = i32::from(attack_hp) - 1;
        }
    }
}

// DisposeOfCapturedCity is evaluated on the transferred city, while
// its pre-conquest occupation record is still available.
fn disposition(s: &GameState, c: &City, from: PlayerId) -> CaptureDisposition {
    let owner = c.owner;
    let p = s.players().get(owner).unwrap();
    let favors_liberation = p.leader == Some(c6_rules::Leader::JohnCurtin);
    let restore = |id| {
        id != from && id != owner && (favors_liberation || s.diplomacy().get(owner, id).alliance)
    };
    let founder = c.original_owner;
    if restore(founder)
        || (founder != from
            && s.players()
                .get(founder)
                .is_some_and(|q| q.kind != PlayerKind::Major))
    {
        return CaptureDisposition::Liberate;
    }
    if c.owner_before_occupation.is_some_and(restore) {
        return CaptureDisposition::LiberatePrevious;
    }
    if p.cities.len() >= 3
        && ownership::can_raze(s, c, owner)
        && ((!s.board().has_fresh_water(c.plot) && !s.board().is_coastal_land(c.plot))
            || crate::diplomacy::loyalty::captured_identity_pressure_q8(s, c, owner) < -10 * 256)
    {
        return CaptureDisposition::Raze;
    }
    CaptureDisposition::Keep
}

pub(super) fn take_city(w: &mut WorldMut<'_>, attacker: UnitId, city: CityId) -> Option<CityId> {
    let u = w.state().units().get(attacker)?;
    let owner = u.owner;
    let player = w.state().players().get(owner)?;
    let major = player.kind == PlayerKind::Major;
    let computer = player.computer_difficulty().is_some();
    let c = w.state().cities().get(city)?;
    let plot = c.plot;
    let previous_owner = c.owner;
    let prior = c.owner_before_occupation.unwrap_or(previous_owner);
    // The option count uses the pre-transfer predecessor, before the
    // attacker replaces a peacetime predecessor with the immediate loser.
    let automatic_return = prior == owner && c.original_owner == owner;
    let predecessor = if c.occupied {
        c.owner_before_occupation.unwrap_or(previous_owner)
    } else {
        previous_owner
    };
    let defended: Vec<_> = c
        .districts
        .iter()
        .filter_map(|&id| w.state().districts().get(id))
        .filter(|d| d.plot != plot && !d.pillaged && d.max_hp > 0)
        .map(|d| d.plot)
        .collect();
    clear_garrison(w, attacker, plot, previous_owner, Some(city));
    destroy_buildings(w, city, plot);
    for p in defended {
        clear_garrison(w, attacker, p, previous_owner, Some(city));
    }
    if major {
        // XP2 truncates the surviving population. Trait overrides set the
        // percentage retained, independent of the city's founder.
        let retained = crate::modifiers::Evaluation::for_player(w.state(), owner).sum_i32(
            c6_rules::TargetKind::Player,
            c6_rules::Channel::ConquestPopulationPercent,
        );
        let percent = if retained == 0 { 75 } else { retained };
        let prior_population = w.state().cities().get(city).unwrap().population;
        let retained =
            (i32::from(prior_population) * percent / 100).clamp(1, u16::MAX as i32) as u16;
        ownership::transfer_at_population(w, city, owner, 50, retained);
        w.recheck_religious_sites();
        super::formations::on_conquest(w, attacker);
        if computer {
            w.set_city_owner_before_occupation(city, Some(prior));
        }
        if computer || !automatic_return {
            w.set_pending_capture(Some(PendingCapture {
                city,
                previous_owner,
            }));
        }
        let city_state = w.state().cities().get(city).unwrap();
        let hp = city_state.max_hp;
        let occupied = city_state.occupied && prior != owner;
        w.set_city_combat_and_occupation(city, hp - hp / 2, Some(predecessor), occupied);
        w.check_occupation_claim(owner, prior);
        if w.state()
            .players()
            .get(previous_owner)
            .is_some_and(|p| p.kind != PlayerKind::FreeCities)
        {
            crate::traits::conquered(w, owner, city);
        }
        crate::diplomacy::agendas::luxuries_changed(w, &[owner]);
        gossip::notify(w, Gossip::Conquered(city), owner, Some(previous_owner));
        crate::diplomacy::congress::emergency::hostile::captured(w, city, previous_owner);
        if computer {
            let choice = match &w.runtime().controller {
                Some(c) => c.captured_city(w.state(), owner, city),
                None => Some(disposition(
                    w.state(),
                    w.state().cities().get(city).unwrap(),
                    previous_owner,
                )),
            };
            if let Some(choice) = choice
                && ownership::validate_disposition(w.state(), owner, city, choice).is_ok()
            {
                ownership::resolve(w, city, choice);
            }
            return w.state().cities().get(city).map(|_| city);
        }
    } else {
        economy::wonder_construction::abandon(w, city);
        crate::lifecycle::losing_city(w, city);
        crate::combat::air::evacuate_razed_city(w, city);
        crate::progression::great_people::transfer_wonders(w, city, None);
        crate::lifecycle::free_cities::disband(w, city);
        economy::stockpile::remove_front(w, city);
        ownership::remove(w, city);
    }
    major.then_some(city)
}

fn clear_garrison(
    w: &mut WorldMut<'_>,

    attacker: UnitId,
    plot: c6_core::PlotId,
    owner: c6_core::PlayerId,
    offlimits: Option<CityId>,
) {
    let r = w.rules();
    let mut units: Vec<_> = w.state().units_at(plot).collect();
    // Each layer resolves in reverse arrival order. A stationed spy
    // belongs to the separate spy roster, handled on city transfer.
    units.reverse();
    units.sort_by_key(|&id| {
        w.state().units().get(id).map_or(0, |u| {
            let def = r.unit(u.kind);
            if def.on_primary_layer() {
                0
            } else if def.flags.is_trader {
                2
            } else {
                1
            }
        })
    });
    for id in units {
        let Some(u) = w
            .state()
            .units()
            .get(id)
            .copied()
            .filter(|u| u.owner == owner && u.plot == plot)
        else {
            continue;
        };
        let def = r.unit(u.kind);
        if matches!(
            crate::movement::capture::try_capture(w, attacker, id, offlimits),
            crate::movement::capture::Resolution::Failed
        ) {
            w.delay_unit_death(id);
            if def.religious_strength > 0 {
                let actor = w.state().units().get(attacker).unwrap().owner;
                super::theology::condemn(w, actor, &u);
            }
        }
    }
}

fn destroy_buildings(w: &mut WorldMut<'_>, city: CityId, plot: c6_core::PlotId) {
    let r = w.rules();
    let Some(d) = w
        .state()
        .board()
        .district(plot)
        .and_then(|id| w.state().districts().get(id))
    else {
        return;
    };
    let kind = d.kind;
    let center = w.state().cities().get(city).unwrap().plot == plot;
    let buildings = w.state().cities().get(city).unwrap().buildings;
    for i in buildings.iter_ones() {
        let b = &r.buildings[i];
        if center && b.palace {
            // Combat destroys the Palace before Transfer snapshots the
            // collections. A noncombat transfer only clears its location.
            crate::diplomacy::agendas::building(w, city);
            w.remove_city_building(city, b.kind);
            w.remove_works_in_venue(city, crate::state::works::Venue::Building(b.kind));
        } else if center && b.outer_defense_hp > 0 {
            crate::diplomacy::agendas::building(w, city);
            w.remove_city_building(city, b.kind);
            // Transfer recomputes capacity after preserving pre-removal damage.
        } else if b.pillageable
            && !b.palace
            && (b.district == kind || r.district(kind).replaces == Some(b.district))
        {
            crate::progression::government::pillage_building(w, city, b.kind);
        }
    }
}

pub(super) fn take_district(w: &mut WorldMut<'_>, attacker: UnitId, id: c6_core::DistrictId) {
    let d = *w.state().districts().get(id).unwrap();
    let owner = w.state().cities().get(d.city).unwrap().owner;
    clear_garrison(w, attacker, d.plot, owner, None);
    destroy_buildings(w, d.city, d.plot);
    w.set_district_pillaged(id, true);
}

#[test]
fn district_and_unit_overkill_use_the_same_tie_break() {
    for (mut a, mut d, expected) in [
        (9, 10, (9, 10)),
        (10, 10, (9, 10)),
        (11, 10, (11, 9)),
        (10, 11, (9, 11)),
    ] {
        resolve_lethal(10, 10, &mut a, &mut d);
        assert_eq!((a, d), expected);
    }
}

#[cfg(test)]
mod isibongo;
#[cfg(test)]
mod zulu_defenses;
