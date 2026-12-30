use super::*;
use c6_core::UnitKind;
use c6_sim::combat::{
    self,
    air::{Order, available_base},
};
use c6_sim::state::{ProductionItem, air::Base};
use c6_sim::{CombatOrder, MovementOrder};

fn train(w: &mut WorldMut<'_>, city: CityId, kind: UnitKind) -> UnitId {
    let def = stock_rules().unit(kind);
    if let Some(resource) = def.prereq_resource {
        let owner = w.state().cities().get(city).unwrap().owner;
        {
            w.change_resource_stock(
                owner,
                c6_core::ResourceKind::new((resource.index()) as u16),
                i32::from(def.resource_cost),
            )
        };
    }
    economy::complete_item(w, city, ProductionItem::Unit(kind));
    w.state().flights().last().unwrap().unit
}

#[test]
fn carrier_moves_and_sinks_with_its_aircraft() {
    let r = stock_rules();
    let (mut sim, (carrier, plane, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 18);
        for x in 5..8 {
            w.set_terrain(plot(x), Terrain::Coast, false)
        }
        let carrier = spawn(w, A, UnitKind::AircraftCarrier, 5);
        let plane = train(w, home, UnitKind::Fighter);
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
    let mut context = c6_sim::SimRuntime::setup();
    s.world_mut(&mut context).remove_unit(carrier);

    assert!(s.units().get(plane).is_none() && s.flights().is_empty());
}

#[test]
fn lethal_aa_still_allows_bomb_damage_in_forecast_and_execution() {
    let (mut sim, (plane, defender, aa)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        let plane = train(w, home, UnitKind::Bomber);
        w.set_unit_hp(plane, 1);
        let defender = spawn(w, B, UnitKind::Infantry, 6);
        let aa = spawn(w, B, UnitKind::AntiairGun, 7);
        w.set_war(A, B, true);
        (plane, defender, aa)
    });
    let mode = AttackMode::Bombard;
    let plan = combat::prepare_unit_attack(sim.world(), A, plane, mode, plot(6)).unwrap();
    assert_eq!(plan.defense.anti_air.unwrap(), aa);
    let preview = combat::forecast_attack(sim.world(), plan);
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
    let r = stock_rules();
    let (mut sim, (fighter, bombers)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let enemy = found(w, B, 13);
        w.set_war(A, B, true);
        let fighter = train(w, home, UnitKind::Fighter);
        economy::complete_item(
            w,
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
        let bombers = [
            train(w, enemy, UnitKind::Bomber),
            train(w, enemy, UnitKind::Bomber),
        ];
        spawn(w, A, UnitKind::Infantry, 7);
        spawn(w, A, UnitKind::Infantry, 6);
        spawn(w, B, UnitKind::Scout, 8);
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
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(B);
    let mut sim = Simulator::from_snapshot(s);
    for (i, attacker) in bombers.into_iter().enumerate() {
        let mode = AttackMode::Bombard;
        let plan = combat::prepare_unit_attack(sim.world(), B, attacker, mode, plot(7 - i as u32))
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
    let rules = stock_rules();
    let plane = UnitKind::Fighter;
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
                economy::complete_item(
                    w,
                    city,
                    ProductionItem::District {
                        kind,
                        plot: plot(4),
                    },
                );
                let id = w.state().board().district(plot(4)).unwrap();
                if pillaged {
                    w.set_district_pillaged(id, true);
                }
            }
            for _ in 0..used {
                train(w, city, plane);
            }
            {
                w.grant_tech(A, rules.unit(plane).prereq_tech.unwrap());
            };
            {
                w.set_gold(A, 1_000_000);
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((c6_core::ResourceKind::Aluminum.index()) as u16),
                    10,
                );
            };
            city
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(available_base(rules, sim.state(), A, Base::Center(city)).is_some());
        assert_eq!(
            v.aerodrome_capacity(city),
            (district && !pillaged).then_some((used, 2))
        );
        assert_eq!(v.production_cost(city, item).is_some(), allowed);
        assert_eq!(
            v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
                .is_some(),
            allowed
        );
        assert_eq!(
            sim.execute(
                A,
                Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item
                })
            )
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
    for hp in [0, 2] {
        let (mut sim, (city, plane)) = scenario(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            |w| {
                let home = found(w, A, 3);
                let city = found(w, B, 8);
                found(w, C, 17);
                w.set_city_hp(city, hp);
                spawn(w, A, UnitKind::Warrior, 7);
                w.set_war(A, B, true);
                (city, train(w, home, UnitKind::Bomber))
            },
        );
        let mode = AttackMode::Bombard;
        let plan = combat::prepare_unit_attack(sim.world(), A, plane, mode, plot(8)).unwrap();
        let preview = combat::forecast_attack(sim.world(), plan);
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
    let (mut sim, (carrier, plane)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 18);
        w.set_terrain(plot(5), Terrain::Coast, false);
        let carrier = spawn(w, A, UnitKind::AircraftCarrier, 5);
        let plane = train(w, home, UnitKind::Fighter);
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
