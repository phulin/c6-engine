use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_sim::CityOrder;
use c6_sim::state::ProductionItem::{self, Building, Project};

fn steel(w: &mut WorldMut<'_>, owner: PlayerId) {
    let r = stock_rules();
    let (tech, hp) = r.urban_defenses.unwrap();
    assert_eq!(hp, 400);
    w.edit_player(owner, |player| player.set_current_tech(Some(tech)));
    assert_eq!(
        c6_sim::progression::credit_science(w, owner, 1_000_000),
        Some(tech)
    );
}

fn repair() -> ProductionItem {
    Project(
        stock_rules()
            .projects
            .iter()
            .find(|p| p.repair_outer_defenses)
            .unwrap()
            .kind,
    )
}

#[test]
fn steel_replaces_walls_preserves_damage_and_prevents_further_construction() {
    let r = stock_rules();
    let (sim, (city, new)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 7);
        found(w, B, 20);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 37;
        });
        for wall in [BuildingKind::AncientWalls, BuildingKind::MedievalWalls] {
            w.edit_player_facts(A, |facts| {
                facts
                    .techs
                    .insert(r.building(wall).prereq_tech.unwrap().index())
            });
        }
        steel(w, A);
        (city, found(w, A, 13))
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for (id, hp, wall) in [
        (city, 337, BuildingKind::MedievalWalls),
        (new, 400, BuildingKind::AncientWalls),
    ] {
        let c = sim.state().cities().get(id).unwrap();
        assert_eq!((c.outer_hp, c.outer_max_hp), (hp, 400));
        assert!(
            !view
                .iter_producible_items(id)
                .collect::<Vec<_>>()
                .contains(&Building(wall))
        );
        assert_eq!(
            view.iter_producible_items(id)
                .collect::<Vec<_>>()
                .contains(&repair()),
            id == city
        );
    }
}

#[test]
fn steel_stops_both_siege_support_effects_and_live_hits_stamp_cooldown() {
    for support in [UnitKind::BatteringRam, UnitKind::SiegeTower] {
        let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 8);
            steel(w, B);
            w.set_war(A, B, true);
            spawn(w, A, support, 7);
            (city, spawn(w, A, UnitKind::Warrior, 7))
        });
        let preview = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(8))
            .unwrap()
            .forecast;
        let expected = c6_sim::combat::compute_damage(
            preview.attacker_strength,
            preview.defender_strength,
            c6_sim::combat::COMBAT_FORECAST_ROLL,
            200,
        );
        assert_eq!(preview.wall_damage, expected * 15 / 100);
        assert!(preview.defender_damage <= 1);
        attack(&mut sim, unit, 8);
        let s = sim.state();
        assert!(s.cities().get(city).unwrap().outer_hp < 400);
        assert_eq!(
            s.districts()
                .get(s.board().district(plot(8)).unwrap())
                .unwrap()
                .last_damage_turn,
            Some(s.turn())
        );
    }
}

#[test]
fn conquest_with_steel_restores_absolute_damage_without_the_old_walls() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        steel(w, A);
        let city = found(w, B, 8);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.hp = 1;
            c.outer_max_hp = 100;
            c.outer_hp = 0;
        });
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(c.owner, A);
    assert_eq!((c.outer_hp, c.outer_max_hp), (300, 400));
    assert!(!c.has_building(BuildingKind::AncientWalls));
    assert_eq!(
        s.districts()
            .get(s.board().district(plot(8)).unwrap())
            .unwrap()
            .last_damage_turn,
        None
    );
}

#[test]
fn rebellion_preserves_per_city_urban_defenses() {
    let (mut sim, city) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let city = found(w, B, 6);
            steel(w, B);
            let rival = found(w, C, 10);
            w.edit_city(rival, |c| c.population = 30);
            w.set_met(B, C);
            found(w, PlayerId::new(3), 2);
            w.edit_city(city, |c| {
                c.loyalty = 1;
                c.outer_hp = 311;
            });
            city
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(
        s.players().get(c.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(c.identity.inherited_urban_defenses, 400);
    assert_eq!((c.outer_hp, c.outer_max_hp), (311, 400));
}

#[test]
fn repair_checks_every_completed_district_and_converts_each_credit_in_parallel() {
    let r = stock_rules();
    let (mut sim, (city, fort)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 7);
        found(w, B, 20);
        let fort = ground::fort(w, city);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.building(BuildingKind::MedievalWalls)
                    .prereq_tech
                    .unwrap()
                    .index(),
            )
        });
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 75;
        });
        w.edit_district(fort, |d| {
            d.outer_max_hp = 100;
            d.outer_hp = 62;
            d.last_damage_turn = Some(4);
        });
        w.set_turn(6);
        (city, fort)
    });
    let item = repair();
    let set = Command::City(CityOrder::Produce {
        append: false,
        city,
        item,
    });
    assert!(sim.validate(A, &set).is_err());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_turn(7);
    sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&item)
    );
    assert!(
        !view
            .iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&Building(BuildingKind::MedievalWalls))
    );
    sim.execute(A, set).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (gain, center, site, cost) in [
        (125, 87, 74, 300),
        (200, 100, 94, 200),
        (60, 100, 99, 0),
        (11, 100, 100, 0),
    ] {
        let order = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap();
        assert_eq!((order.progress, order.fraction, order.cost), (0, 0, cost));
        let done = economy::credit_production(&mut w, city, gain);
        assert_eq!(done, (site == 100).then_some(item));
        assert_eq!(w.state().cities().get(city).unwrap().outer_hp, center);
        assert_eq!(w.state().districts().get(fort).unwrap().outer_hp, site);
    }
    let sim = Simulator::from_snapshot(state);
    let options = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_producible_items(city)
        .collect::<Vec<_>>();
    assert!(options.contains(&Building(BuildingKind::MedievalWalls)));
    assert!(!options.contains(&item));
}

#[test]
fn akkad_retains_full_melee_and_anti_cavalry_wall_damage_after_steel() {
    for (kind, percent) in [
        (UnitKind::Warrior, 100),
        (UnitKind::Spearman, 100),
        (UnitKind::Horseman, 15),
    ] {
        let (mut sim, (city, unit)) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                let city = found(w, B, 8);
                steel(w, B);
                w.set_war(A, B, true);
                w.edit_player(C, |player| {
                    player.city_state = Some(c6_rules::CityState::Akkad)
                });
                w.set_met(A, C);
                w.add_envoys(A, C, 3);
                (city, spawn(w, A, kind, 7))
            },
        );
        let preview = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(8))
            .unwrap()
            .forecast;
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        let roll = rng.below(12) as i32;
        let wall = |roll| {
            c6_sim::combat::compute_damage(
                preview.attacker_strength,
                preview.defender_strength,
                roll,
                200,
            ) * percent
                / 100
        };
        assert_eq!(
            preview.wall_damage,
            wall(c6_sim::combat::COMBAT_FORECAST_ROLL)
        );
        attack(&mut sim, unit, 8);
        assert_eq!(
            i32::from(sim.state().cities().get(city).unwrap().outer_hp),
            400 - wall(roll)
        );
    }
}

#[path = "urban/native_repairs.rs"]
mod native_repairs;
