use super::*;
use crate::{economy::plot_yields, lifecycle::apply_found_city};
use c6_core::NaturalWonderKind;
use c6_rules::{Leader, stock_rules};
use crate::state::{Board, Player, PlayerKind};

fn america(width: u16, height: u16, wrap: bool) -> (GameState, PlayerId) {
    let (r, ids) = stock_rules();
    let mut game = GameState::new(
        1,
        1,
        500,
        Board::new(width, height, wrap, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let player = w.add_player(Player::new(
        PlayerId::NONE,
        "America".into(),
        PlayerKind::Major,
        usize::from(width) * usize::from(height),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::BullMoose));
    (game, player)
}

fn two_cities() -> (GameState, PlayerId, CityId, CityId) {
    let (r, ids) = stock_rules();
    let (mut game, player) = america(16, 12, false);
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let [home, other] = [84, 91].map(|i| {
        apply_found_city(
            r,
            ids,
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(i),
            String::new(),
        )
    });
    (game, player, home, other)
}

// GOTM 228, submission 791528: Eiffel Tower, nine parks in seven cities.
// All 39 mountains in host cities have Appeal 7, the other 29 have 6.
#[test]
fn park_appeal_is_city_wide_and_does_not_stack() {
    let (r, _) = stock_rules();
    let (mut game, player, home, other) = two_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let tower = r.wonders.iter().find(|k| k.key == "eiffel_tower").unwrap();
    w.complete_wonder(tower.kind, other, PlotId::new(90));
    let [peak, control] = [85, 92].map(PlotId::new);
    for q in [peak, control] {
        w.set_terrain(q, Terrain::Mountain, false);
    }
    assert_eq!(appeal(r, w.state(), peak), 6);
    let mut bases = vec![];
    for north in [132, 134] {
        let plots = site(w.state(), PlotId::new(north)).unwrap();
        for q in plots {
            w.transfer_territory(home, q);
        }
        bases.push(plots[3]);
        let park = Park {
            founder: player,
            city: home,
            plots,
        };
        w.create_park(park);
        assert_eq!(appeal(r, w.state(), peak), 7);
        assert_eq!(appeal(r, w.state(), control), 6);
        assert_eq!(appeal(r, w.state(), plots[0]), 3);
    }
    w.set_terrain(peak, Terrain::Coast, false);
    assert_eq!(appeal(r, w.state(), peak), 0);
    w.set_natural_wonder(peak, NaturalWonderKind::new(0));
    assert_eq!(appeal(r, w.state(), peak), 8);
    for base in bases {
        w.transfer_territory(other, base);
    }
    assert_eq!(appeal(r, w.state(), peak), 7);
    assert_eq!(appeal(r, w.state(), control), 7);
}

#[test]
fn breathtaking_yields_require_appropriate_neighbors_and_persona() {
    let (r, _) = stock_rules();
    let (mut game, player, home, _) = two_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let q = PlotId::new(85);
    let bonuses = |s: &GameState| {
        let y = plot_yields(r, s, q, Some(player));
        (y.culture, y.science)
    };
    let [a, b, c, d, ..] = w.state().board().geometry().neighbors_raw(q);
    w.set_feature(a, Feature::Woods);
    w.set_feature(b, Feature::Woods);
    w.set_terrain(c, Terrain::Mountain, false);
    assert_eq!(appeal(r, w.state(), q), 3);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.set_terrain(d, Terrain::Mountain, false);
    assert_eq!(appeal(r, w.state(), q), 4);
    assert_eq!(bonuses(w.state()), (200, 200));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::TeddyRoosevelt));
    assert_eq!(bonuses(w.state()), (0, 0));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::BullMoose));
    w.set_feature(a, Feature::None);
    w.set_feature(b, Feature::None);
    w.set_terrain(c, Terrain::Grassland, false);
    w.set_terrain(d, Terrain::Grassland, false);
    w.edit_city(home, |city| city.engineers.appeal = 4);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.transfer_territory(home, a);
    w.complete_wonder(r.wonders[0].kind, home, a);
    assert_eq!(bonuses(w.state()), (200, 0));
    w.set_wonder_pillaged(a, true);
    // The building needs repair, but the internal district is intact.
    assert_eq!(w.state().operating_wonder_city(r.wonders[0].kind), None);
    assert_eq!(bonuses(w.state()), (200, 0));
    w.destroy_wonder(a);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.set_natural_wonder(b, NaturalWonderKind::new(0));
    let y = bonuses(w.state());
    w.player_mut(player).unwrap().set_leader(None);
    let base = bonuses(w.state());
    assert_eq!((y.0 - base.0, y.1 - base.1), (0, 200));
}

#[test]
fn candidates_need_passage_and_ignore_fallout() {
    let (r, ids) = stock_rules();
    let (mut game, actor, home, _) = two_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let north = PlotId::new(132);
    for q in site(w.state(), north).unwrap() {
        w.transfer_territory(home, q);
        w.set_terrain(q, Terrain::Mountain, false);
    }
    let unit = crate::world::spawn_unit(r, &mut w, actor, ids.naturalist, north, None);
    assert!(prepare(r, w.state(), actor, unit, north).is_none());
    w.set_terrain(north, Terrain::Plains, false);
    w.set_fallout(north, 5);
    assert!(prepare(r, w.state(), actor, unit, north).is_some());
}

#[test]
fn rejected_overlap_cannot_block_a_third_park() {
    let (r, ids) = stock_rules();
    let (mut game, actor, home, _) = two_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    w.edit_city(home, |c| c.engineers.appeal = 2);
    let [a, b, c] = [164, 165, 166].map(PlotId::new);
    for north in [a, b, c] {
        for q in site(w.state(), north).unwrap() {
            w.transfer_territory(home, q);
        }
    }
    // The first two parks share a middle tile, as do the last two.
    w.set_terrain(a, Terrain::Mountain, false);
    w.set_terrain(site(w.state(), a).unwrap()[3], Terrain::Mountain, false);
    let score = |north| {
        site(w.state(), north)
            .unwrap()
            .into_iter()
            .map(|q| appeal(r, w.state(), q))
            .sum::<i32>()
    };
    assert!(score(a) > score(b) && score(b) > score(c));
    let unit = crate::world::spawn_unit(r, &mut w, actor, ids.naturalist, b, None);
    assert!(prepare(r, w.state(), actor, unit, b).is_none());
    w.move_unit(unit, c);
    assert!(prepare(r, w.state(), actor, unit, c).is_some());
}

#[test]
fn park_ties_include_candidates_from_other_cities() {
    let (r, ids) = stock_rules();
    let (mut game, actor) = america(40, 12, false);
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let [home, other] = [364, 380].map(|i| {
        let id = apply_found_city(
            r,
            ids,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(i),
            String::new(),
        );
        w.edit_city(id, |c| c.engineers.appeal = 2);
        id
    });
    // Two overlapping diamonds at home. A strip in another city supplies
    // the other 27. Each is worth eight Appeal.
    let [west, east, last] = [164, 165, 195].map(PlotId::new);
    for i in (169..=195).rev().chain([165, 164]) {
        for q in site(w.state(), PlotId::new(i)).unwrap() {
            w.transfer_territory(if i <= 165 { home } else { other }, q);
        }
    }
    let shared = site(w.state(), west).unwrap()[2];
    let unit = crate::world::spawn_unit(r, &mut w, actor, ids.naturalist, shared, None);
    let wins =
        |s: &GameState| [west, east].map(|north| prepare(r, s, actor, unit, north).is_some());
    assert_eq!(wins(w.state()), [false, true]);
    // A goody counts as an improvement and removes exactly one site.
    w.place_village(last);
    assert_eq!(wins(w.state()), [true, false]);
    assert!(w.take_goody(last));
    w.place_camp(last, 1);
    assert_eq!(wins(w.state()), [true, false]);
}

#[test]
fn park_amenities_reorder_large_equidistant_city_lists() {
    let (r, ids) = stock_rules();
    let (mut game, actor) = america(65, 65, false);
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let base = PlotId::new(32 * 65 + 32);
    let geometry = w.state().board().geometry();
    let sites: Vec<_> = geometry
        .neighborhood(base, 30)
        .filter(|&q| geometry.distance(base, q) == 30)
        .step_by(6)
        .take(29)
        .collect();
    let host = apply_found_city(
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(base.raw() + 3),
        String::new(),
    );
    let plots = site(w.state(), PlotId::new(base.raw() + 130)).unwrap();
    for q in plots {
        w.transfer_territory(host, q);
    }
    w.create_park(Park {
        founder: actor,
        city: host,
        plots,
    });
    for (i, q) in sites.into_iter().enumerate() {
        apply_found_city(r, ids, &mut w, actor, UnitId::NONE, q, String::new());
        if i >= 27 {
            let grants = awards(w.state(), actor);
            assert_eq!(grants[0], (host, 2));
            let recipients: Vec<_> = grants
                .iter()
                .enumerate()
                .filter_map(|(j, &(_, n))| (n == 1).then_some(j))
                .collect();
            assert_eq!(
                recipients,
                if i == 27 {
                    [1, 2, 3, 4]
                } else {
                    [26, 27, 28, 29]
                }
            );
        }
    }
}

#[test]
fn park_designation_refreshes_escorts_and_only_spends_surviving_designators_moves() {
    let (r, ids) = stock_rules();
    let mountie = r
        .units
        .iter()
        .find(|u| u.key == "canada_mountie")
        .unwrap()
        .kind;
    for (kind, companion, logistics, moved) in [
        (ids.naturalist, ids.warrior, false, false),
        (ids.naturalist, ids.warrior, true, true),
        (mountie, ids.builder, false, true),
    ] {
        let (mut game, actor, home, _) = two_cities();
        let mut context = crate::SimRuntime::setup();
        let mut w = game.world_mut(&mut context);
        let north = PlotId::new(132);
        for q in site(w.state(), north).unwrap() {
            w.transfer_territory(home, q);
            w.set_feature(q, Feature::Woods);
        }
        let unit = crate::world::spawn_unit(r, &mut w, actor, kind, north, None);
        let other = crate::world::spawn_unit(r, &mut w, actor, companion, north, None);
        w.link_escort(unit, other);
        let points = w.state().units().get(other).unwrap().movement;
        if logistics {
            let policy = r
                .policies
                .iter()
                .find(|p| p.key == "logistics")
                .unwrap()
                .kind;
            w.player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .push(policy);
        }
        assert!(!w.state().units().get(other).unwrap().has_moved);
        let park = prepare(r, w.state(), actor, unit, north).unwrap();
        apply(r, &mut w, actor, unit, park);
        let survivor = w.state().units().get(other).unwrap();
        assert_eq!(survivor.has_moved, moved);
        assert_eq!(survivor.movement, points);
        assert!(!survivor.acted_this_turn);
        if kind == mountie {
            let guard = w.state().units().get(unit).unwrap();
            assert!(guard.has_moved && guard.movement.is_zero() && guard.acted_this_turn);
            assert_eq!(guard.charges, 1);
            assert!(survivor.escort.is_some());
        } else {
            assert!(w.state().units().get(unit).is_none());
            assert!(survivor.escort.is_none());
        }
    }
}
