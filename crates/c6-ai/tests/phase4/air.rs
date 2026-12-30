use super::*;
use c6_sim::combat::{
    self,
    air::{Order, available_base},
};
use c6_sim::{CombatOrder, MovementOrder};
use c6_state::{ProductionItem, air::Base};

fn train(w: &mut WorldMut<'_>, city: CityId, kind: UnitKind) -> UnitId {
    let def = stock_rules().0.unit(kind);
    if let Some(resource) = def.prereq_resource {
        let owner = w.state().cities().get(city).unwrap().owner;
        w.player_mut(owner).unwrap().strategic_stock_mut()[resource.index()] +=
            i32::from(def.resource_cost);
    }
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(stock_rules().0, w, &rt, city, ProductionItem::Unit(kind));
    w.state().flights().last().unwrap().unit
}

#[test]
fn carrier_moves_and_sinks_with_its_aircraft() {
    let (r, ids) = stock_rules();
    let (mut sim, (carrier, plane, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 18);
        for x in 5..8 {
            w.set_terrain(plot(x), Terrain::Coast, false)
        }
        let carrier = spawn(w, A, ids.aircraft_carrier, 5);
        let plane = train(w, home, ids.fighter);
        (carrier, plane, home)
    });
    assert!(available_base(r, sim.state(), A, Base::Center(home)).is_none());
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveTo {
                unit: plane,
                destination: plot(5)
            })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::Air(Order::Rebase {
            unit: plane,
            base: Base::Carrier(carrier),
        }),
    )
    .unwrap();
    assert!(available_base(r, sim.state(), A, Base::Center(home)).is_some());
    assert!(sim.state().units().get(plane).unwrap().movement.is_zero());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: carrier,
            to: plot(6),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(plane).unwrap().plot, plot(6));
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut rt = SimRuntime::rebuild(&s);
    s.world_mut(&mut log).remove_unit(carrier);
    rt.sync_spatial(r, &s, &mut log);
    rt.verify_matches_rebuild(&s).unwrap();
    assert!(s.units().get(plane).is_none() && s.flights().is_empty());
}

#[test]
fn lethal_aa_still_allows_bomb_damage_in_forecast_and_execution() {
    let (r, ids) = stock_rules();
    let (mut sim, (plane, defender, aa)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        let plane = train(w, home, ids.bomber);
        w.edit_unit(plane, |u| u.hp = 1);
        let defender = spawn(w, B, ids.infantry, 6);
        let aa = spawn(w, B, ids.antiair_gun, 7);
        w.set_war(A, B, true);
        (plane, defender, aa)
    });
    let mode = AttackMode::Bombard;
    let plan = combat::prepare_unit_attack(r, sim.state(), sim.runtime(), A, plane, mode, plot(6))
        .unwrap();
    assert_eq!(plan.defense.anti_air.unwrap(), aa);
    let preview = combat::forecast_attack(r, sim.state(), sim.runtime(), plan);
    assert!(preview.attacker_damage >= 1);
    assert!(preview.defender_damage > 0);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: plane,
            mode,
            plot: plot(6),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(plane).is_none());
    assert!(sim.state().units().get(defender).unwrap().hp < 100);
    assert!(sim.state().flights().is_empty());
}

#[test]
fn patrol_intercepts_repeatedly_from_the_deployed_plot() {
    let (r, ids) = stock_rules();
    let (mut sim, (fighter, bombers)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let enemy = found(w, B, 13);
        w.set_war(A, B, true);
        let fighter = train(w, home, ids.fighter);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            enemy,
            ProductionItem::District {
                kind: r
                    .districts
                    .iter()
                    .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
                    .unwrap()
                    .kind,
                plot: plot(12),
            },
        );
        let bombers = [train(w, enemy, ids.bomber), train(w, enemy, ids.bomber)];
        spawn(w, A, ids.infantry, 7);
        spawn(w, A, ids.infantry, 6);
        spawn(w, B, ids.scout, 8);
        (fighter, bombers)
    });
    sim.execute(
        A,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: plot(6),
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new()).set_active_player(B);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for (i, attacker) in bombers.into_iter().enumerate() {
        let mode = AttackMode::Bombard;
        let plan = combat::prepare_unit_attack(
            r,
            sim.state(),
            sim.runtime(),
            B,
            attacker,
            mode,
            plot(7 - i as u32),
        )
        .unwrap();
        assert_eq!(plan.defense.interceptor, Some(fighter));
        if i == 0 {
            sim.execute(
                B,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    mode,
                    plot: plot(7),
                }),
            )
            .unwrap();
        }
    }
}
#[path = "air/defense.rs"]
mod defense;
#[path = "air/sites.rs"]
mod sites;

#[path = "air/deployment.rs"]
mod deployment;

#[path = "air/strips.rs"]
mod strips;

#[test]
fn center_is_a_base_but_training_and_gold_need_a_free_operational_aerodrome_slot() {
    let (rules, i) = stock_rules();
    let plane = i.fighter;
    let item = ProductionItem::Unit(plane);
    let kind = rules
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    for (district, pillaged, used, allowed) in [
        (false, false, 0, false),
        (true, true, 0, false),
        (true, false, 2, false),
        (true, false, 1, true),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 19);
            if district {
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(
                    rules,
                    w,
                    &rt,
                    city,
                    ProductionItem::District {
                        kind,
                        plot: plot(4),
                    },
                );
                let id = w.state().board().district(plot(4)).unwrap();
                if pillaged {
                    w.edit_district(id, |d| d.pillaged = true);
                }
            }
            for _ in 0..used {
                train(w, city, plane);
            }
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(rules.unit(plane).prereq_tech.unwrap());
            p.set_gold(1_000_000);
            p.strategic_stock_mut()[i.aluminum.index()] = 10;
            city
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(available_base(rules, sim.state(), A, Base::Center(city)).is_some());
        assert_eq!(
            v.aerodrome_capacity(city),
            (district && !pillaged).then_some((used, 2))
        );
        assert_eq!(v.production_cost(city, item).is_some(), allowed);
        assert_eq!(v.gold_purchase_cost(city, item).is_some(), allowed);
        assert_eq!(
            sim.execute(A, Command::City(CityOrder::PurchaseGold { city, item }))
                .is_ok(),
            allowed
        );
        if allowed {
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .aerodrome_capacity(city),
                Some((2, 2))
            );
        }
    }
}

#[test]
fn protected_garrisons_use_the_same_floor_for_air_strikes_as_ground_combat() {
    let (r, ids) = stock_rules();
    for hp in [0, 2] {
        let (mut sim, (city, plane)) = scenario(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            |w| {
                let home = found(w, A, 3);
                let city = found(w, B, 8);
                found(w, C, 17);
                w.edit_city(city, |c| c.hp = hp);
                spawn(w, A, ids.warrior, 7);
                w.set_war(A, B, true);
                (city, train(w, home, ids.bomber))
            },
        );
        let mode = AttackMode::Bombard;
        let plan =
            combat::prepare_unit_attack(r, sim.state(), sim.runtime(), A, plane, mode, plot(8))
                .unwrap();
        let preview = combat::forecast_attack(r, sim.state(), sim.runtime(), plan);
        assert_eq!(preview.defender_damage, i32::from(hp) - 1);
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: plane,
                mode,
                plot: plot(8),
            }),
        )
        .unwrap();
        assert_eq!(sim.state().cities().get(city).unwrap().hp, 1);
        assert!(sim.state().pending_capture().is_none());
    }
}

#[path = "air/transport.rs"]
mod transport;

#[test]
fn disband_carrier_removes_its_wing_and_does_not_pay_salvage() {
    let ids = stock_rules().1;
    let (mut sim, (carrier, plane)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 18);
        w.set_terrain(plot(5), Terrain::Coast, false);
        let carrier = spawn(w, A, ids.aircraft_carrier, 5);
        let plane = train(w, home, ids.fighter);
        (carrier, plane)
    });
    sim.execute(
        A,
        Command::Air(Order::Rebase {
            unit: plane,
            base: Base::Carrier(carrier),
        }),
    )
    .unwrap();
    let gold = sim.state().players().get(A).unwrap().gold;
    sim.execute(A, Command::Unit(UnitOrder::Delete { unit: carrier }))
        .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, gold);
    assert!(sim.state().flights().is_empty() && sim.state().units().get(plane).is_none());
}

#[path = "air/duel.rs"]
mod duel;
