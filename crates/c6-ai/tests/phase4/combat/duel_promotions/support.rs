use super::*;
use c6_core::UnitKind;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::movement;

fn issue(sim: &mut Simulator, cmd: Command) {
    let mut copy = restore(sim.state());
    let actor = sim.state().active_player();
    assert_eq!(
        sim.execute(actor, cmd.clone()).unwrap(),
        copy.execute(actor, cmd).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
}

fn step(unit: UnitId, to: PlotId) -> Command {
    Command::Movement(MovementOrder::MoveUnit { unit, to })
}

#[test]
fn linked_convoy_keeps_siege_mobile_while_a_stationary_source_falls_behind() {
    for linked in [false, true] {
        let (mut sim, (unit, convoy, mid, to, target)) = duel_on(
            |w, [from, mid, to]| {
                let target = w
                    .state()
                    .board()
                    .geometry()
                    .neighbor(to, Direction::East)
                    .unwrap();
                w.set_terrain(target, Terrain::Grassland, false);
                w.set_feature(target, Feature::None);
                spawn_at(w, B, kind("infantry"), target);
                let unit = spawn_at(w, A, kind("artillery"), from);
                let convoy = spawn_at(w, A, kind("supply_convoy"), from);
                if linked {
                    w.link_escort(unit, convoy);
                }
                w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
                (unit, convoy, mid, to, target)
            },
            |b, [from, mid, to]| {
                !b.crosses_river(from, mid)
                    && !b.crosses_river(mid, to)
                    && b.geometry().neighbor(to, Direction::East).is_some_and(|q| {
                        b.is_passable_land(q)
                            && b.improvement(q).is_none()
                            && !b.has_goody(q)
                            && b.natural_wonder(q).is_none()
                    })
            },
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        let stop = q.reach(unit, 2).iter().find(|a| a.plot == to).unwrap();
        assert_eq!(
            (stop.turn, stop.unit_remaining),
            (1, Some(MovementPoints::ONE))
        );
        loop {
            issue(&mut sim, Command::EndTurn);
            if sim.state().active_player() == A {
                break;
            }
        }
        assert_eq!(
            sim.state().units().get(convoy).unwrap().movement,
            MovementPoints::from_whole(5)
        );
        issue(&mut sim, step(unit, mid));
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_attack_after_moving(unit)
        );
        issue(&mut sim, step(unit, to));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_attack_after_moving(unit), linked);
        assert_eq!(v.can_attack(unit, AttackMode::Bombard, target), linked);
        let command = Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Bombard,
            plot: target,
        });
        assert_eq!(sim.validate(A, &command).is_ok(), linked);
        if linked {
            issue(&mut sim, command);
            assert!(sim.state().units().get(unit).unwrap().xp > 0);
            assert_eq!(sim.state().units().get(convoy).unwrap().xp, 0);
        }
    }
}

#[test]
fn convoy_stack_limit_is_independent_of_commanders_and_healing() {
    let r = stock_rules();
    let (sim, (unit, worker, ship, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        let unit = spawn(w, A, kind("swordsman"), 4);
        w.edit_player(A, |player| {
            player.strategic_stock[c6_core::ResourceKind::Iron.index()] = 1
        });
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            u.hp = 30;
        });
        let general = spawn(w, A, kind("great_general"), 4);
        let person = c6_rules::great_people::individuals()
            .find(|(_, d)| d.key == "sun_tzu")
            .unwrap()
            .0;
        w.great_people_mut()
            .past
            .push(c6_sim::state::great_people::Past {
                cost: 0,
                person,
                turn: 1,
                recipient: Some((A, general)),
            });
        for x in [3, 5] {
            spawn(w, A, kind("supply_convoy"), x);
        }
        w.set_terrain(plot(6), Terrain::Coast, false);
        let worker = spawn(w, A, kind("builder"), 6);
        w.edit_unit(worker, |u| u.embarked = true);
        let ship = spawn(w, A, kind("galley"), 6);
        let enemy = spawn(w, B, kind("warrior"), 2);
        (unit, worker, ship, enemy)
    });
    let s = sim.state();
    let mp = |id| movement::max_movement(r, s, id);
    assert_eq!(mp(unit), MovementPoints::from_whole(4));
    assert_eq!(
        mp(worker),
        MovementPoints::from_whole(movement::base_moves(r, s, s.units().get(worker).unwrap()) + 1)
    );
    assert_eq!(
        mp(ship),
        MovementPoints::from_whole(r.unit(kind("galley")).base_movement.into())
    );
    assert_eq!(mp(enemy), MovementPoints::from_whole(2));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.own_unit(unit)
            .map(|u| c6_sim::movement::orders::recovery(sim.world(), u)),
        Some(50)
    );
    let mut q = v.spatial_queries(Default::default());
    let stop = q.reach(unit, 2).iter().find(|a| a.plot == plot(5)).unwrap();
    assert_eq!(stop.unit_remaining, Some(MovementPoints::from_whole(3)));
}

#[test]
fn linked_battery_moves_to_the_primary_plot_and_loses_eligibility_at_sea() {
    for water in [false, true] {
        let (mut sim, (unit, battery, plane, to)) = duel_on(
            |w, [from, to, enemy]| {
                if water {
                    w.set_terrain(to, Terrain::Coast, false);
                    w.edit_player_facts(A, |facts| {
                        facts.techs.insert(
                            stock_rules()
                                .techs
                                .iter()
                                .find(|t| t.key == "shipbuilding")
                                .unwrap()
                                .kind
                                .index(),
                        )
                    });
                }
                let unit = spawn_at(w, A, kind("machine_gun"), from);
                let battery = spawn_at(w, A, kind("antiair_gun"), from);
                w.link_escort(unit, battery);
                let plane = spawn_at(w, B, kind("fighter"), enemy);
                veteran(w, plane, &["cockpit_armor", "strafe"]);
                (unit, battery, plane, to)
            },
            |b, [from, to, _]| !b.crosses_river(from, to),
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let expected = v.forecast_air_defense_at(unit, plane, to).unwrap();
        assert_eq!(
            expected.strike.visible_defense.anti_air,
            (!water).then_some(battery)
        );
        issue(&mut sim, step(unit, to));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.forecast_air_defense_at(unit, plane, to).unwrap(),
            expected
        );
        assert_eq!(sim.state().units().get(battery).unwrap().embarked, water);
        assert_eq!(
            c6_sim::combat::air::forecast(sim.world(), B, plane, to)
                .unwrap()
                .combat,
            expected.strike.combat
        );
    }
}

#[test]
fn landing_discards_destroyer_convoy_before_its_supporting_shot() {
    let (mut sim, (unit, ship, plane, to)) = duel(|w, [from, to, enemy]| {
        w.set_terrain(from, Terrain::Coast, false);
        let unit = spawn_at(w, A, kind("infantry"), from);
        w.edit_unit(unit, |u| u.embarked = true);
        let ship = spawn_at(w, A, kind("destroyer"), from);
        veteran(w, ship, &["embolon", "reinforced_hull", "convoy"]);
        w.link_escort(unit, ship);
        let plane = spawn_at(w, B, kind("fighter"), enemy);
        (unit, ship, plane, to)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let f = v.forecast_air_defense_at(unit, plane, to).unwrap();
    assert_eq!(f.strike.visible_defense.anti_air, Some(ship));
    assert_eq!(
        f.strike.from_anti_air,
        combat::compute_damage(100, 100, 6, 100)
    );
    issue(&mut sim, step(unit, to));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.own_unit(ship).unwrap().escort.is_none());
    assert_eq!(v.forecast_air_defense_at(unit, plane, to).unwrap(), f);
}

#[test]
fn functioning_and_defensible_center_requirements_diverge_after_a_blast() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, B, 6);
        let center = w.state().board().district(plot(6)).unwrap();
        let unit = spawn(w, B, UnitKind::Archer, 6);
        let invader = spawn(w, A, UnitKind::Warrior, 5);
        let ranged = spawn(w, A, UnitKind::Archer, 4);
        veteran(w, unit, &["garrison"]);
        veteran(w, invader, &["battlecry", "commando", "urban_warfare"]);
        veteran(w, ranged, &["garrison", "incendiaries"]);
        let scores = |w: &WorldMut<'_>| {
            let s = w.state();
            let rt = SimRuntime::rebuild(s);
            let site = Some(combat::CombatTarget::City(city));
            [
                combat::evaluate_unit_strength(
                    c6_sim::World::from_parts(r, s, &rt),
                    unit,
                    false,
                    AttackMode::Ranged,
                    Some(combat::CombatTarget::Unit(ranged)),
                    plot(4),
                    plot(6),
                ),
                combat::evaluate_unit_strength(
                    c6_sim::World::from_parts(r, s, &rt),
                    invader,
                    true,
                    AttackMode::Melee,
                    site,
                    plot(5),
                    plot(6),
                ),
                combat::evaluate_unit_strength(
                    c6_sim::World::from_parts(r, s, &rt),
                    ranged,
                    true,
                    AttackMode::Ranged,
                    site,
                    plot(4),
                    plot(6),
                ),
            ]
        };
        let [a, b, c] = scores(w);
        w.edit_district(center, |d| d.pillaged = true);
        assert_eq!(scores(w), [a - 10, b - 10, c]);
    });
}

#[test]
fn district_strike_counts_both_naval_promotions_and_stops_at_the_next_level() {
    let (mut sim, (city, target, worker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 6);
        found(w, B, 17);
        w.set_war(A, B, true);
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 100;
            c.strikes_remaining = 1;
        });
        w.set_terrain(plot(8), Terrain::Coast, false);
        let target = spawn(w, B, kind("destroyer"), 8);
        veteran(w, target, &["embolon", "reinforced_hull", "convoy"]);
        w.edit_unit(target, |u| u.xp = 149);
        let worker = spawn(w, B, kind("builder"), 8);
        w.edit_unit(worker, |u| u.embarked = true);
        w.link_escort(target, worker);
        (city, target, worker)
    });
    let attack = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .forecast_strike(combat::strikes::Site::City(city), target)
        .unwrap();
    assert_eq!(attack.defender_strength, 105);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .own_unit(target)
            .and_then(|u| PlayerView::from_simulator(&sim, B)
                .unwrap()
                .projected_site_return_at(target, plot(6), u.plot)),
        Some(attack)
    );
    issue(
        &mut sim,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)),
    );
    let unit = sim.state().units().get(target).unwrap();
    assert_eq!((unit.xp, unit.level), (150, 3));
    assert!(unit.can_promote());
    assert_eq!(sim.state().units().get(worker).unwrap().xp, 0);
}
