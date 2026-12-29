//! XP2 melee overkill, city-center destruction and transfer.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::{SimRuntime, economy, lifecycle::ownership};
use c6_core::{CityId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{PendingCapture, PlayerKind, WorldMut};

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

pub(super) fn take_city(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    attacker: UnitId,
    city: CityId,
) -> Option<CityId> {
    let u = w.state().units().get(attacker)?;
    let owner = u.owner;
    let major = w.state().players().get(owner)?.kind == PlayerKind::Major;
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
    clear_garrison(rules, w, rt, attacker, plot, previous_owner, Some(city));
    destroy_buildings(rules, w, city, plot);
    for p in defended {
        clear_garrison(rules, w, rt, attacker, p, previous_owner, Some(city));
    }
    if major {
        // XP2 truncates the surviving population. Trait overrides set the
        // percentage retained, independent of the city's founder.
        let retained = crate::modifiers::sum_i32(
            rules,
            w.state(),
            c6_rules::TargetKind::Player,
            c6_rules::Channel::ConquestPopulationPercent,
            &crate::modifiers::EvalContext::for_player(owner),
        );
        let percent = if retained == 0 { 75 } else { retained };
        let prior_population = w.state().cities().get(city).unwrap().population;
        let retained =
            (i32::from(prior_population) * percent / 100).clamp(1, u16::MAX as i32) as u16;
        ownership::transfer_at_population(rules, w, city, owner, 50, retained);
        super::formations::on_conquest(rules, w, attacker);
        w.check_occupation_claim(owner, prior);
        if !automatic_return {
            w.set_pending_capture(Some(PendingCapture {
                city,
                previous_owner,
            }));
        }
        w.edit_city(city, |c| {
            c.owner_before_occupation = Some(predecessor);
            c.hp = c.max_hp - c.max_hp / 2;
        });
        if w.state()
            .players()
            .get(previous_owner)
            .is_some_and(|p| p.kind != PlayerKind::FreeCities)
        {
            crate::traits::conquered(rules, w, owner, city);
        }
        gossip::notify(w, Gossip::Conquered(city), owner, Some(previous_owner));
        crate::diplomacy::congress::emergency::hostile::captured(rules, w, city, previous_owner);
    } else {
        economy::wonder_construction::abandon(rules, w, city);
        crate::lifecycle::losing_city(rules, w, city);
        crate::combat::air::evacuate_razed_city(rules, w, city);
        crate::progression::great_people::transfer_wonders(rules, w, city, None);
        crate::lifecycle::free_cities::disband(w, city);
        economy::stockpile::remove_front(rules, w, city);
        ownership::remove(rules, w, city);
    }
    major.then_some(city)
}

fn clear_garrison(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    attacker: UnitId,
    plot: c6_core::PlotId,
    owner: c6_core::PlayerId,
    offlimits: Option<CityId>,
) {
    let mut units: Vec<_> = rt.units_at(plot).collect();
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
            .filter(|u| u.owner == owner && super::air::position(r, w.state(), u) == plot)
        else {
            continue;
        };
        let def = r.unit(u.kind);
        if matches!(
            crate::movement::capture::try_capture(r, w, attacker, id, offlimits),
            crate::movement::capture::Resolution::Failed
        ) {
            w.delay_unit_death(id);
            if def.religious_strength > 0 {
                let actor = w.state().units().get(attacker).unwrap().owner;
                super::theology::condemn(r, w, actor, &u);
            }
        }
    }
}

fn destroy_buildings(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, plot: c6_core::PlotId) {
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
            crate::diplomacy::agendas::structure(r, w, city);
            w.remove_city_building(city, b.kind);
            w.edit_works(city, |works| {
                works.retain(|work| work.slot.venue != c6_state::works::Venue::Building(b.kind))
            });
        } else if center && b.outer_defense_hp > 0 {
            crate::diplomacy::agendas::structure(r, w, city);
            w.remove_city_building(city, b.kind);
            // Transfer recomputes capacity after preserving pre-removal damage.
        } else if b.pillageable
            && !b.palace
            && (b.district == kind || r.district(kind).replaces == Some(b.district))
        {
            crate::progression::government::pillage_building(r, w, city, b.kind);
        }
    }
}

pub(super) fn take_district(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    attacker: UnitId,
    id: c6_core::DistrictId,
) {
    let d = *w.state().districts().get(id).unwrap();
    let owner = w.state().cities().get(d.city).unwrap().owner;
    clear_garrison(r, w, rt, attacker, d.plot, owner, None);
    destroy_buildings(r, w, d.city, d.plot);
    w.damage_district(r, id);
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

#[cfg(test)]
mod gotm_218;
