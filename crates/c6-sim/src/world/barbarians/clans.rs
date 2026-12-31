//! Barbarian Clans activation and conversion.
pub(super) mod live;
use crate::WorldMut;
use crate::state::PlayerKind;
use crate::{
    lifecycle,
    movement::{ownership, placement},
};
use c6_core::{EntityId, GovernmentKind, PlayerId, TribeId};

// XP2 refreshes all records on tribe creation, city founding and post-load.
// Retirement alone does not stop a later payment contributing to conversion.
pub(crate) fn refresh_conversion(w: &mut WorldMut<'_>) -> Option<PlayerId> {
    w.state().clan_claim_counter()?;
    let barb = w
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)?
        .0;
    for n in 0..w.state().tribes().len() {
        let Some(clan) = w.state().tribes()[n].clan else {
            continue;
        };
        let id = TribeId::from_index(n);
        let enabled = eligible(w, barb, id);
        if (clan.conversion_points >= 0) != enabled {
            w.set_clan_conversion_enabled(id, enabled);
        }
    }
    Some(barb)
}

fn eligible(w: &WorldMut<'_>, barb: PlayerId, id: TribeId) -> bool {
    let s = w.state();
    let t = &s.tribes()[id.index()];
    // Conversion validity depends on the location and available seats.
    // Only the per-turn roll, timer and theft require a living tribe.
    !s.clan_seats().is_empty()
        && s.players().slot_count() < 64
        && s.board().owner(t.camp).is_none()
        && lifecycle::settlement::site(s, barb, t.camp, false).is_ok()
}

pub(super) fn advance(w: &mut WorldMut<'_>, barb: PlayerId, id: TribeId) {
    let t = &w.state().tribes()[id.index()];
    if !t.alive {
        return;
    }
    let Some(clan) = t.clan else {
        return;
    };
    if clan.conversion_points >= 0 && w.draw_gameplay(100) > 50 {
        let increment = ((clan.conversion_points as f32).ln() as i32).max(1);
        w.change_clan_conversion_points(id, increment);
    }
    if w.state().clan_claim_counter().is_some() {
        if !w.state().tribes()[id.index()].bribes.is_empty() {
            w.age_tribe_bribes(id);
        }
        live::steal(w, barb, id);
    }
}

pub(super) fn expel_foreign_units(w: &mut WorldMut<'_>, barb: PlayerId, id: TribeId) {
    let camp = w.state().tribes()[id.index()].camp;
    // XP2 snapshots each map layer separately. An earlier removal can
    // also destroy a carrier's aircraft before their layer is visited.
    for layer in w.state().unit_layers() {
        let mut foreign: Vec<_> = w
            .state()
            .units_at(camp)
            .filter_map(|id_on_plot| {
                let u = w.unit(id_on_plot);
                (w.rules().unit(u.kind).layer_mask() == layer
                    && (u.owner != barb || u.tribe != Some(id)))
                .then(|| (w.state().arrival_order(id_on_plot), id_on_plot))
            })
            .collect();
        foreign.sort_unstable();
        for (_, unit) in foreign {
            placement::expel_from_camp(w, unit);
        }
    }
}

// ClansManager chooses once after every living tribe has activated, using
// total conversion points as weights, including any overshoot.
pub(super) fn convert(w: &mut WorldMut<'_>, barb: PlayerId) {
    let r = w.rules();
    let threshold = w.state().game_speed().adjust(120);
    let mut total = 0;
    let mut candidates = Vec::new();
    for (i, t) in w.state().tribes().iter().enumerate() {
        let id = TribeId::from_index(i);
        if let Some(clan) = t.clan
            && clan.conversion_points >= threshold
            && eligible(w, barb, id)
        {
            total += clan.conversion_points as u32;
            candidates.push((id, total));
        }
    }
    if total == 0 {
        return;
    }
    let roll = w.draw_gameplay(total);
    let (id, _) = candidates.into_iter().find(|&(_, end)| roll < end).unwrap();
    let t = &w.state().tribes()[id.index()];
    let plot = t.camp;
    let clan = t.clan.unwrap();
    let roles = match t.name.kind {
        c6_rules::barbarians::TribeKind::Clan(k) => k
            .roles()
            .map(|tag| tag.and_then(|tag| live::best(w.state(), barb, id, tag))),
        _ => clan.best_units,
    };
    let (&(identity, difficulty), rest) = w.state().clan_seats().split_first().unwrap();
    w.set_clan_seats(rest.to_vec());
    // SetStartingEra precedes city placement. No normal start package,
    // government, founder, prior discoveries or inherited barbarian techs.
    let mut p = w.state().new_player(
        identity.name().to_owned(),
        PlayerKind::CityState,
        GovernmentKind::NONE,
    );
    p.city_state = Some(identity);
    p.clan_origin = Some(id);
    p.start_plot = Some(plot);
    let starting_era = w.state().world_era();
    p.highest_melee_strength = 0;
    for kind in roles.into_iter().flatten() {
        let u = r.unit(kind);
        p.highest_melee_strength = p.highest_melee_strength.max(u.melee);
        p.highest_ranged_strength = p.highest_ranged_strength.max(u.ranged);
        p.highest_bombard_strength = p.highest_bombard_strength.max(u.bombard);
    }
    let owner = w.insert_player(p);
    w.set_era(owner, starting_era);
    // SetStartingEra dispatches even for an Ancient start. This signal
    // precedes founding and the first activation's research-based update.
    w.set_computer_difficulty(owner, Some(difficulty));

    expel_foreign_units(w, barb, id);
    let members: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(unit, u)| (u.owner == barb && u.tribe == Some(id)).then_some(unit))
        .collect();
    w.remove_camp(plot);
    lifecycle::create_city(w, owner, None, plot, String::new());
    for unit in members {
        ownership::change(w, unit, owner, ownership::Source::Clan);
    }
    // Revealed in the past is sufficient, even outside current sight.
    for n in 0..owner.index() {
        let other = PlayerId::from_index(n);
        if w.state()
            .players()
            .get(other)
            .is_some_and(|p| p.alive && p.discovered.contains(plot.index()))
        {
            crate::diplomacy::meetings::contact(w, other, owner, plot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scenarios::{BARB, CAMP, setup};
    use super::*;
    use c6_core::{PlotId, StockRng};
    use c6_rules::{
        CityState, Difficulty, Terrain,
        barbarians::{TribeKind, TribeName},
    };

    #[test]
    fn progress_roll_boundary_invalid_sites_and_last_slot() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.form_clan(id, 116, [Some(c6_core::UnitKind::Warrior); 6]);
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        let roll = |v| {
            (0..)
                .map(StockRng::from_seed)
                .find(|rng| {
                    let mut r = *rng;
                    r.below(100) == v
                })
                .unwrap()
        };
        w.set_gameplay_rng(roll(50));
        advance(&mut w, BARB, id);
        convert(&mut w, BARB);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 116);
        w.set_gameplay_rng(roll(51));
        advance(&mut w, BARB, id);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 120);
        w.set_terrain(CAMP, Terrain::Coast, false);
        convert(&mut w, BARB);
        assert_eq!(w.state().clan_seats().len(), 1);
        // The live placement check vetoes conversion, but the stored
        // balance changes only at the next refresh.
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 120);
        w.set_clan_claim_counter(0);
        refresh_conversion(&mut w);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, -1);
        let calls = w.state().rng().gameplay.call_count();
        advance(&mut w, BARB, id);
        let disabled = w.state().tribes()[0].clan.unwrap();
        assert_eq!(disabled.conversion_points, -1);
        assert_eq!(w.state().rng().gameplay.call_count(), calls);
        w.set_terrain(CAMP, Terrain::Grassland, false);
        refresh_conversion(&mut w);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 0);
        w.set_gameplay_rng(roll(51));
        advance(&mut w, BARB, id);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 1);
        let plot = PlotId::new(115);
        w.place_camp(plot, 1);
        let other = w
            .start_tribe(
                plot,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 2,
                },
            )
            .unwrap();
        for (id, points) in [(id, 120), (other, 240)] {
            w.form_clan(id, points, [Some(c6_core::UnitKind::Warrior); 6]);
        }
        // The major knows this site, so meeting the new minor also
        // rolls for a quest. An exhausted slot list draws nothing.
        w.set_gameplay_rng(roll(40));
        convert(&mut w, BARB);
        assert_eq!(w.state().rng().gameplay.call_count(), 2);
        assert!(w.state().board().has_camp(CAMP));
        assert!(w.state().city_at_plot(plot).is_some());
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, -1);
        advance(&mut w, BARB, id);
        convert(&mut w, BARB);
        assert_eq!(w.state().rng().gameplay.call_count(), 2);
        assert_eq!(w.state().players().slot_count(), 3);
    }

    #[test]
    fn failed_camp_expulsion_immediately_frees_the_foreign_slot() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let major = PlayerId::new(1);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        let unit = crate::world::spawn_unit(&mut w, major, c6_core::UnitKind::Warrior, CAMP, None);
        for n in 0..w.board().plot_count() {
            let p = c6_core::PlotId::from_index(n);
            if p != CAMP && w.board().geometry().distance(CAMP, p) <= 2 {
                w.set_terrain(p, c6_rules::Terrain::Mountain, false);
            }
        }
        expel_foreign_units(&mut w, BARB, id);
        assert!(w.state().units().get(unit).is_none());
        assert_eq!(
            w.state()
                .players()
                .get(major)
                .unwrap()
                .delayed_unit_types()
                .count(),
            0
        );
    }

    #[test]
    fn foreign_occupants_leave_before_conversion_and_cannot_claim_clearance() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let major = PlayerId::new(1);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.form_clan(id, 120, [Some(c6_core::UnitKind::Warrior); 6]);
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        let foreign =
            crate::world::spawn_unit(&mut w, major, c6_core::UnitKind::Warrior, CAMP, None);
        convert(&mut w, BARB);
        let s = w.state();
        let u = s.units().get(foreign).unwrap();
        assert!(u.movement.is_zero());
        assert!((1..=2).contains(&s.board().geometry().distance(CAMP, u.plot)));
        assert_eq!(s.players().get(major).unwrap().gold, 0);
        assert_eq!(s.tribes()[0].rampage_target, None);
        let (_, c) = s.city_at_plot(CAMP).unwrap();
        assert!(!c.has_building(c6_core::BuildingKind::AncientWalls));
        assert!(c.has_building(c6_core::BuildingKind::Palace));
    }

    #[test]
    fn activation_recomputes_personal_era_for_both_converted_and_standard_minors() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_world_era(c6_rules::Era::Modern);
        let mut regular = w.state().new_player(
            String::new(),
            PlayerKind::CityState,
            GovernmentKind::Chiefdom,
        );
        regular.setup_facts().era = c6_rules::Era::Industrial;
        let initial = w.insert_player(regular);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.form_clan(id, 120, [Some(c6_core::UnitKind::Warrior); 6]);
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        convert(&mut w, BARB);
        let owner = w.state().city_at_plot(CAMP).unwrap().1.owner;
        assert_eq!(
            w.state().players().get(owner).unwrap().clan_origin,
            Some(id)
        );
        crate::progression::grant_technology(&mut w, owner, c6_core::TechKind::Engineering);
        for player in [initial, owner] {
            crate::progression::activate_era(&mut w, player);
        }
        assert_eq!(
            w.state().players().get(initial).unwrap().era,
            c6_rules::Era::Ancient
        );
        assert_eq!(
            w.state().players().get(owner).unwrap().era,
            c6_rules::Era::Classical
        );
        assert_eq!(
            w.state().board().route_tier(CAMP),
            c6_core::RouteTier::Modern
        );
    }
}
