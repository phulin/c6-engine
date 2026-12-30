use super::*;
use c6_core::UnitKind;

fn reload(sim: &Simulator) -> Simulator {
    Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    )
}

fn enter(unit: UnitId, attack: bool) -> Command {
    if attack {
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            plot: plot(8),
            mode: AttackMode::Melee,
        })
    } else {
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) })
    }
}

#[test]
fn failed_attack_into_awards_war_department_healing_but_movement_and_capture_do_not() {
    let r = stock_rules();
    let department = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_military")
        .unwrap()
        .kind;
    for (attack, kind, linked, expected) in [
        (true, UnitKind::BatteringRam, false, 75),
        (false, UnitKind::BatteringRam, false, 55),
        (true, UnitKind::Builder, false, 55),
        (true, UnitKind::Builder, true, 75),
        (false, UnitKind::Builder, true, 55),
    ] {
        let (mut sim, (guard, old)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            found(w, B, 15);
            w.add_city_building(home, department);
            w.set_war(A, B, true);
            let guard = spawn(w, A, UnitKind::Warrior, 7);
            w.edit_unit(guard, |u| u.hp = 55);
            if linked {
                let ram = spawn(w, A, UnitKind::BatteringRam, 7);
                w.link_escort(guard, ram);
            }
            (guard, spawn(w, B, kind, 8))
        });
        let mut rng = sim.state().rng().gameplay;
        // GenerateMeleeUnitVsUnitCombatResults still rolls a support
        // target's retaliation even though AttackInto skips the exchange.
        if attack && kind == UnitKind::BatteringRam {
            rng.below(12);
        }
        sim.execute(A, enter(guard, attack)).unwrap();
        let s = sim.state();
        let u = s.units().get(guard).unwrap();
        assert_eq!((u.hp, u.attacks_remaining, u.xp), (expected, 1, 0));
        assert_eq!(s.rng().gameplay, rng);
        assert!(s.units().get(old).is_none());
        assert_eq!(
            s.units()
                .iter()
                .any(|(id, _)| s.captured_from(id) == Some(B)),
            kind == UnitKind::Builder && !(linked && attack)
        );
    }
}

#[test]
fn reloaded_captive_inherits_fortification_and_only_its_controller_sees_embark_permission() {
    let r = stock_rules();
    for pillaged in [true, false] {
        let (mut sim, (guard, old)) = scenario(&[PlayerKind::Major; 3], |w| {
            found(w, A, 2);
            found(w, B, 15);
            found(w, C, 21);
            w.set_met(A, B);
            w.set_war(A, B, true);
            w.player_facts_mut(B)
                .unwrap()
                .techs
                .insert(r.embark_tech.unwrap().index());
            w.set_improvement(plot(8), c6_core::ImprovementKind::Fort);
            if pillaged {
                w.damage_improvement(plot(8));
            }
            let old = spawn(w, B, UnitKind::Builder, 8);
            w.edit_unit(old, |u| {
                u.hp = 31;
                u.charges = 1;
            });
            (spawn(w, A, UnitKind::Warrior, 7), old)
        });
        sim.execute(A, enter(guard, false)).unwrap();
        let sim = reload(&sim);
        let s = sim.state();
        let (id, u) = s
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Builder)
            .unwrap();
        assert_ne!(id, old);
        assert_eq!(
            (u.hp, u.charges, u.fortified_turns),
            (31, 1, if pillaged { 0 } else { 2 })
        );
        assert!(u.movement.is_zero() && u.acted_this_turn);
        for actor in [A, B, C] {
            let v = PlayerView::from_simulator(&sim, actor).unwrap();
            assert_eq!(
                v.own_unit(id)
                    .and_then(|_| sim.state().captured_from(id))
                    .filter(|&id| v.has_met(id)),
                (actor == A).then_some(B)
            );
            assert_eq!(
                (v.own_unit(id).is_some()
                    && c6_sim::movement::can_embark(sim.rules(), sim.state(), id)),
                actor == A
            );
            assert!(
                !(v.own_unit(old).is_some()
                    && c6_sim::movement::can_embark(sim.rules(), sim.state(), old))
            );
            assert_eq!(
                v.own_unit(old)
                    .and_then(|_| sim.state().captured_from(old))
                    .filter(|&id| v.has_met(id)),
                None
            );
        }
    }
}

#[test]
fn attack_places_the_captive_first_while_move_to_gives_the_village_to_the_scout() {
    for attack in [true, false] {
        let (mut sim, scout) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 15);
            w.player_mut(A)
                .unwrap()
                .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
            w.set_war(A, B, true);
            w.place_village(plot(8));
            spawn(w, B, UnitKind::Builder, 8);
            spawn(w, A, UnitKind::Scout, 7)
        });
        let mut copy = reload(&sim);
        let report = sim.execute(A, enter(scout, attack)).unwrap();
        assert_eq!(copy.execute(A, enter(scout, attack)).unwrap(), report);
        assert_eq!(copy.state(), sim.state());

        let s = sim.state();
        let builder = s
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Builder && u.plot == plot(8))
            .unwrap()
            .0;
        assert_eq!(s.arrival_order(builder) < s.arrival_order(scout), attack);
        assert_eq!(s.units().get(scout).unwrap().xp > 0, !attack);
    }
}

#[test]
fn captured_center_retreats_before_transfer_and_liberation_expels_only_the_new_visitors() {
    let r = stock_rules();
    let general = r
        .units
        .iter()
        .find(|u| u.key == "great_general")
        .unwrap()
        .kind;
    let (mut sim, (city, guard, officer, trader, worker)) =
        scenario(&[PlayerKind::Major; 3], |w| {
            found(w, A, 2);
            found(w, B, 15);
            let city = found(w, C, 8);
            w.transfer_city(city, B);
            w.set_alive(C, false);
            w.edit_city(city, |c| {
                c.hp = 1;
                c.is_original_capital = false;
            });
            w.set_met(A, B);
            w.set_war(A, B, true);
            let escort = spawn(w, B, UnitKind::Warrior, 8);
            let officer = spawn(w, B, general, 8);
            w.link_escort(escort, officer);
            spawn(w, B, UnitKind::Builder, 15);
            (
                city,
                spawn(w, A, UnitKind::Warrior, 7),
                officer,
                spawn(w, B, UnitKind::Trader, 8),
                spawn(w, B, UnitKind::Builder, 8),
            )
        });
    attack(&mut sim, guard, 8);
    let s = sim.state();
    let survivor = s.units().get(officer).unwrap();
    assert_eq!((survivor.plot, survivor.escort), (plot(15), None));
    assert!(survivor.movement.is_zero());
    assert!(s.units().get(trader).is_none() && s.units().get(worker).is_none());
    let captive = s
        .units()
        .iter()
        .find(|(id, _)| s.captured_from(*id) == Some(B))
        .unwrap()
        .0;
    for disposition in [Choice::Keep, Choice::Liberate] {
        let mut branch = reload(&sim);
        branch
            .execute(
                A,
                Command::City(CityOrder::ResolveCapture { city, disposition }),
            )
            .unwrap();
        let s = branch.state();
        for id in [guard, captive] {
            let u = s.units().get(id).unwrap();
            assert_eq!(u.owner, A);
            assert_eq!(u.plot == plot(8), disposition == Choice::Keep);
        }
        assert_eq!(s.units().get(officer).unwrap().plot, plot(15));
        assert_eq!(s.captured_from(captive), Some(B));
    }
}

#[test]
fn coastal_raid_retreat_moves_only_the_first_victim_and_preserves_the_formation() {
    let r = stock_rules();
    let kind = |key| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let (mut sim, (ship, support, officer)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        w.set_war(A, B, true);
        w.set_terrain(plot(7), Terrain::Coast, false);
        let ship = spawn(w, A, kind("privateer"), 7);
        // A support and a civilian remain linked after their guard dies.
        let guard = spawn(w, B, UnitKind::Warrior, 8);
        let officer = spawn(w, B, kind("great_general"), 8);
        let support = spawn(w, B, UnitKind::BatteringRam, 8);
        w.link_escort(guard, support);
        w.link_escort(guard, officer);
        w.delay_unit_death(guard);
        (ship, support, officer)
    });
    sim.execute(
        A,
        Command::Combat(CombatOrder::CoastalRaid {
            unit: ship,
            plot: plot(8),
        }),
    )
    .unwrap();
    let sim = reload(&sim);
    let s = sim.state();
    let ram = s.units().get(support).unwrap();
    assert_eq!(ram.plot, plot(8));
    assert_eq!(s.units().get(officer).unwrap().plot, plot(15));
    assert_eq!(
        s.escort_group(support).members().collect::<Vec<_>>(),
        [support, officer]
    );
    assert_eq!(s.formation_plot(ram), plot(15));
}
