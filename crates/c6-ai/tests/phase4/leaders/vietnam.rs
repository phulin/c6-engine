use super::*;
use c6_core::{BuildingKind, DistrictKind, TechKind, UnitKind};
use c6_rules::Feature;
use c6_sim::state::ProductionItem::{self, District};
use c6_sim::{
    BuilderAction,
    progression::{culture::city_tourism_per_turn, parks::appeal},
};

fn vietnam(w: &mut WorldMut<'_>, seat: PlayerId) {
    let r = stock_rules();
    let leader = Leader::LadyTrieu;
    let p = w.player_mut(seat).unwrap();
    p.leader = Some(leader);
    p.unique_units.insert(
        r.leader(Some(leader))
            .unwrap()
            .unit(UnitKind::Crossbowman)
            .index(),
    );
    p.unique_districts.insert(
        r.leader(Some(leader))
            .unwrap()
            .district(DistrictKind::Encampment)
            .index(),
    );
}

fn finish(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

// GOTM 218. The city summary in 771432 records these centers first under
// seat 2 and subsequently seat 0. Each district still has the woods found
// at its site in 769830. Replay only those sites and the ownership change.
#[test]
fn gotm218_specialty_woods_survive_transfer_to_indonesia() {
    let r = stock_rules();
    for (center, site, kind, terrain) in [
        (3636, 3552, DistrictKind::HolySite, Terrain::Plains),
        (3464, 3632, DistrictKind::Campus, Terrain::Plains),
        (3629, 3546, DistrictKind::TheaterSquare, Terrain::Grassland),
        (2214, 2130, DistrictKind::TheaterSquare, Terrain::Grassland),
    ] {
        let mut state = GameState::new(
            1,
            1,
            500,
            Board::new(84, 54, true, terrain),
            r.wonders.len(),
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for _ in 0..3 {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                84 * 54,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                c6_core::GovernmentKind::Chiefdom,
            ));
        }
        w.player_mut(A).unwrap().leader = Some(Leader::Gitarja);
        vietnam(&mut w, C);
        let home = PlotId::new(center);
        let plot = PlotId::new(site);
        if center == 3464 {
            w.set_terrain(home, Terrain::Desert, true);
            w.set_resource(home, c6_core::ResourceKind::Iron);
        }
        if center == 2214 {
            w.set_feature(home, Feature::Woods);
        }
        let settler = spawn_at(&mut w, C, UnitKind::Settler, home);
        let city = lifecycle::apply_found_city(&mut w, C, settler, home, format!("City {center}"));
        w.claim_plot_for_city(city, plot);
        w.set_feature(plot, Feature::Woods);
        let def = r.district(kind);
        let p = w.player_mut(C).unwrap();
        p.techs.insert(TechKind::Mining.index());
        if let Some(t) = def.prereq_tech {
            p.techs.insert(t.index());
        }
        if let Some(c) = def.prereq_civic {
            p.civics.insert(c.index());
        }
        let item = District { kind, plot };
        economy::can_produce(r, w.state(), city, item).unwrap();
        // Ordinary placement on the same plot with Mining clears the woods.
        let mut control = w.state().clone();
        let mut control_log = c6_sim::SimRuntime::setup();
        let mut ordinary = control.world_mut(&mut control_log);
        ordinary.player_mut(C).unwrap().leader = None;
        finish(&mut ordinary, city, item);
        assert_eq!(ordinary.state().board().feature(plot), Feature::None);
        finish(&mut w, city, item);
        assert_eq!(w.state().board().feature(plot), Feature::Woods);
        if kind == DistrictKind::Campus {
            finish(
                &mut w,
                city,
                ProductionItem::Building(BuildingKind::Library),
            );
            assert!(
                economy::building_output(r, w.state(), city, BuildingKind::Library)
                    .unwrap()
                    .culture
                    > 0
            );
        }
        // Exercise the preserved district feature with a controlled unit.
        // The archive does not locate individual combatants at capture.
        let voi = r
            .leader(Some(Leader::LadyTrieu))
            .unwrap()
            .unit(UnitKind::Crossbowman);
        let elephant = spawn_at(&mut w, C, voi, plot);
        let check = |state: &GameState, moves, bonus| {
            assert_eq!(
                c6_sim::movement::max_movement(r, state, elephant),
                MovementPoints::from_whole(moves)
            );
            let rt = SimRuntime::rebuild(state);
            let rating = |attacking, target| {
                c6_sim::combat::evaluate_unit_strength(
                    c6_sim::World::from_parts(r, state, &rt),
                    elephant,
                    attacking,
                    AttackMode::Ranged,
                    None,
                    if attacking { plot } else { home },
                    target,
                )
            };
            assert_eq!(rating(true, home), 40);
            assert_eq!(rating(false, plot), 35 + 3 + bonus);
        };
        check(w.state(), 5, 10);
        w.transfer_city(city, A);
        check(w.state(), 4, 5);
        let b = w.state().board();
        assert_eq!(b.feature(plot), Feature::Woods);
        assert_eq!(b.owner(plot), Some(A));
        assert_eq!(b.city_owner(plot), Some(city));
        let d = w
            .state()
            .districts()
            .get(b.district(plot).unwrap())
            .unwrap();
        assert!(d.completed && d.kind == kind && d.city == city);
        if kind == DistrictKind::Campus {
            assert_eq!(
                economy::building_output(r, w.state(), city, BuildingKind::Library)
                    .unwrap()
                    .culture,
                0
            );
        }
    }
}

#[test]
fn vietnam_requires_vegetation_only_for_land_specialties_and_retains_it_without_removal_tech() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        let city = found(w, A, 3);
        found(w, B, 18);
        let site = plot(4);
        let valid = |w: &WorldMut<'_>, kind| {
            economy::valid_district_terrain(
                r,
                w.state(),
                w.state().cities().get(city).unwrap(),
                w.state().players().get(A).unwrap(),
                r.district(kind),
                site,
            )
            .is_ok()
        };
        assert!(!valid(w, DistrictKind::Campus));
        for feature in [Feature::Woods, Feature::Rainforest, Feature::Marsh] {
            w.set_feature(site, feature);
            assert!(valid(w, DistrictKind::Campus));
        }
        w.set_feature(site, Feature::Floodplains);
        assert!(!valid(w, DistrictKind::Campus));
        w.set_feature(site, Feature::None);
        w.set_terrain(site, Terrain::Coast, false);
        assert!(valid(w, DistrictKind::Harbor));
    });
}

#[test]
fn medieval_faires_enables_planting_and_old_growth_appeal_once() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        found(w, A, 3);
        found(w, B, 18);
        let builder = spawn(w, A, UnitKind::Builder, 4);
        let can = |w: &WorldMut<'_>| {
            economy::actions::prepare_builder_action(
                r,
                w.state(),
                A,
                builder,
                BuilderAction::PlantForest,
            )
            .is_ok()
        };
        w.set_feature(plot(2), Feature::Woods);
        let old = |w: &WorldMut<'_>| appeal(r, w.state(), plot(2));
        let before = old(w);
        assert!(!can(w));
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::MedievalFaires.index());
        assert!(can(w));
        assert_eq!(old(w), before + 1);
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(r.forest_planting.unwrap().index());
        assert_eq!(old(w), before + 1);
    });
}

#[test]
fn thanh_on_open_ground_uses_no_population_slot_and_converts_adjacency_at_flight() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        let city = found(w, A, 3);
        found(w, B, 18);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::BronzeWorking.index());
        w.set_feature(plot(4), Feature::Woods);
        finish(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        );
        w.claim_plot_for_city(city, plot(5));
        let kind = r
            .leader(Some(Leader::LadyTrieu))
            .unwrap()
            .district(DistrictKind::Encampment);
        let item = District {
            kind,
            plot: plot(5),
        };
        economy::can_produce(r, w.state(), city, item).unwrap();
        finish(w, city, item);
        assert_eq!(
            economy::district_capacity(r, w.state(), w.state().cities().get(city).unwrap()).used,
            1
        );
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), kind, plot(5)).culture,
            200
        );
        let tourism = |w: &WorldMut<'_>| city_tourism_per_turn(r, w.state(), city).unwrap();
        let before = tourism(w);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Flight.index());
        assert_eq!(tourism(w), before + 2);
        let adjacent = w.state().board().district(plot(4)).unwrap();
        w.edit_district(adjacent, |d| d.pillaged = true);
        assert_eq!(tourism(w), before);
    });
}

#[test]
fn vegetation_checks_exact_ownership_ability_tags_and_refill_sites() {
    use c6_sim::movement::{NavView, max_movement, route};
    let r = stock_rules();
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        found(w, A, 2);
        found(w, B, 14);
        super::super::pacts::agreement(w, A, B, Some(c6_rules::Alliance::Economic));
        for (x, feature, kind, extra) in [
            (3, Feature::Rainforest, UnitKind::Builder, 2),
            (5, Feature::Woods, UnitKind::BatteringRam, 1),
            (6, Feature::BurntWoods, UnitKind::Warrior, 0),
            (7, Feature::BurningRainforest, UnitKind::Warrior, 0),
            (8, Feature::Woods, UnitKind::GreatProphet, 0),
            (9, Feature::Floodplains, UnitKind::Warrior, 0),
            (10, Feature::Marsh, UnitKind::Warrior, 1),
            (13, Feature::Rainforest, UnitKind::Scout, 1),
        ] {
            w.set_feature(plot(x), feature);
            let u = spawn(w, A, kind, x);
            assert_eq!(
                max_movement(r, w.state(), u),
                MovementPoints::from_whole(u32::from(r.unit(kind).base_movement) + extra),
                "{x}"
            );
        }
        let u = spawn(w, A, UnitKind::Warrior, 1);
        w.set_feature(plot(1), Feature::Marsh);
        w.edit_unit(u, |v| v.movement = MovementPoints::ZERO);
        u
    });
    for view in [NavView::Actual, NavView::Observed(A)] {
        let mut rt = SimRuntime::rebuild(sim.state());
        let path = route(r, sim.state(), &mut rt, unit, plot(0), view, 192).unwrap();
        let step = path.last().unwrap();
        assert_eq!(
            (step.turn, step.remaining),
            (1, MovementPoints::from_whole(3))
        );
    }
}

#[test]
fn voi_chien_replaces_crossbow_and_can_move_after_one_shot() {
    let r = stock_rules();
    let voi = r
        .leader(Some(Leader::LadyTrieu))
        .unwrap()
        .unit(UnitKind::Crossbowman);
    assert_ne!(voi, UnitKind::Crossbowman);
    let def = r.unit(voi);
    assert_eq!(
        (
            def.base_movement,
            def.sight,
            def.range,
            def.cost,
            def.maintenance
        ),
        (3, 3, 2, 200, 3)
    );
    assert_eq!(def.upgrade_to, r.unit(UnitKind::Crossbowman).upgrade_to);
    assert!(!def.flags.exerts_zoc);
    let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(def.prereq_tech.unwrap().index());
        economy::can_produce(r, w.state(), city, ProductionItem::Unit(voi)).unwrap();
        assert!(
            economy::can_produce(
                r,
                w.state(),
                city,
                ProductionItem::Unit(UnitKind::Crossbowman)
            )
            .is_err()
        );
        w.set_feature(plot(10), Feature::Rainforest);
        w.set_feature(plot(7), Feature::Marsh);
        spawn(w, B, UnitKind::Warrior, 10);
        spawn(w, A, voi, 8)
    });
    let forecast = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_attacks(attacker)
        .next()
        .unwrap()
        .forecast;
    assert_eq!(forecast.attacker_strength, 45);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker,
            plot: plot(10),
            mode: AttackMode::Ranged,
        }),
    )
    .unwrap();
    let u = sim.state().units().get(attacker).unwrap();
    assert_eq!(
        (u.attacks_remaining, u.movement),
        (0, MovementPoints::from_whole(3))
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: attacker,
            to: plot(7),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(attacker).unwrap().movement,
        MovementPoints::ONE
    );
    assert_eq!(
        c6_sim::movement::max_movement(r, sim.state(), attacker),
        MovementPoints::from_whole(4)
    );
}

#[test]
fn religious_and_military_proposals_use_the_target_while_movement_uses_the_origin() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        found(w, A, 2);
        found(w, B, 16);
        let origin = plot(4);
        w.set_feature(plot(3), Feature::Marsh);
        let apostle = spawn_at(w, A, UnitKind::Apostle, origin);
        let warrior = spawn_at(w, A, UnitKind::Warrior, origin);
        for (u, mode, base) in [
            (
                apostle,
                AttackMode::Theological,
                i32::from(r.unit(UnitKind::Apostle).religious_strength),
            ),
            (warrior, AttackMode::Melee, 20),
        ] {
            for (target, bonus) in [(plot(3), 10), (plot(5), 0)] {
                let state = w.state();
                let rating = c6_sim::combat::evaluate_unit_strength(
                    c6_sim::World::from_parts(r, state, &SimRuntime::rebuild(state)),
                    u,
                    true,
                    mode,
                    None,
                    origin,
                    target,
                );
                assert_eq!(rating, base + bonus);
                assert_eq!(
                    c6_sim::movement::max_movement(r, state, u),
                    state.units().get(u).unwrap().movement
                );
            }
        }
    });
}
