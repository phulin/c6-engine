use super::*;
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_sim::{CityOrder, DiplomacyOrder, UnitOrder};

#[test]
fn black_marketeer_discount_is_local_and_applies_at_reservation_payment_and_purchase() {
    let r = stock_rules();
    let item = Train(UnitKind::Swordsman);
    for established in [false, true] {
        let (sim, (city, other, warrior)) = iron(4);
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        {
            let mut w = state.world_mut(&mut context);
            let promotion = c6_rules::GovernorPromotion::BlackMarketeer;
            let g = promotion.governor();
            {
                w.set_governor_earned(A, g, 1 | promotion.bit());
                w.set_governor_assignment(A, g, city);

                w.add_governor_site(A, g, city, g.turns_to_establish() - u8::from(!established));
            };
        }
        let mut sim = Simulator::from_snapshot(state);
        assert!(
            sim.execute(
                A,
                Command::City(CityOrder::Produce {
                    append: false,
                    city: other,
                    item
                })
            )
            .is_err()
        );
        assert!(economy::actions::prepare_upgrade(r, sim.state(), A, warrior).is_err());
        if !established {
            assert!(
                sim.execute(
                    A,
                    Command::City(CityOrder::Produce {
                        append: false,
                        city,
                        item
                    })
                )
                .is_err()
            );
            assert!(
                sim.execute(
                    A,
                    Command::City(CityOrder::Purchase {
                        currency: c6_sim::economy::Currency::Gold,
                        city,
                        item
                    })
                )
                .is_err()
            );
            continue;
        }
        set(&mut sim, city, item);
        assert_eq!(balance(&sim, ResourceKind::Iron), (4, 0));
        let mut training = Simulator::from_snapshot(sim.snapshot());
        credit(&mut training, city, 1);
        assert_eq!(balance(&training, ResourceKind::Iron), (0, 0));
        sim.execute(
            A,
            Command::City(CityOrder::CancelProduction { city, index: 0 }),
        )
        .unwrap();
        assert_eq!(balance(&sim, ResourceKind::Iron), (4, 4));
        sim.execute(
            A,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item,
            }),
        )
        .unwrap();
        assert_eq!(balance(&sim, ResourceKind::Iron), (0, 0));
    }
}

#[test]
fn healing_requires_one_unreserved_resource_even_without_upkeep() {
    let r = stock_rules();
    for (stock, hp) in [(20, 50), (21, 65)] {
        let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 17);
            let unit = spawn(w, A, UnitKind::Swordsman, 3);
            w.set_unit_hp(unit, 50);
            {
                w.set_current_tech(A, Some(TechKind::Rocketry));
                w.set_current_civic(A, Some(r.civics.last().unwrap().kind));
            };
            {
                w.grant_tech(A, TechKind::IronWorking);
            };
            {
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                    stock,
                );
            };
            (city, unit)
        });
        set(&mut sim, city, Train(UnitKind::Swordsman));
        sim.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut sim);
        assert_eq!(sim.state().units().get(unit).unwrap().hp, hp);
    }
}

#[test]
fn raven_king_discounts_only_levied_units_before_resource_policy_rounding() {
    let r = stock_rules();
    for (key, gold, iron) in [
        (None, 2500, 5),
        (Some("professional_army"), 1000, 5),
        (Some("retinues"), 2500, 3),
        (Some("force_modernization"), 1000, 3),
    ] {
        let (mut sim, (unit, own, line)) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                for (id, x) in [(A, 2), (B, 10), (C, 19)] {
                    found(w, id, x);
                }
                w.set_met(A, C);
                w.add_envoys(A, C, 3);
                let unit = spawn(w, C, UnitKind::Warrior, 3);
                let own = spawn(w, A, UnitKind::Warrior, 1);
                let line = spawn(w, C, r.unit(UnitKind::Musketman).upgrade_to.unwrap(), 2);
                {
                    w.set_gold(A, 100_000);
                };
                {
                    w.grant_tech(A, r.unit(UnitKind::Infantry).prereq_tech.unwrap());
                    w.grant_tech(A, TechKind::IronWorking);
                };
                {
                    w.set_resource_stock(
                        A,
                        c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                        20,
                    );
                };
                {
                    w.set_leader(A, Some(c6_rules::Leader::Matthias));
                };
                if let Some(key) = key {
                    {
                        w.add_active_policy(
                            A,
                            r.policies.iter().find(|p| p.key == key).unwrap().kind,
                        );
                    };
                }
                (unit, own, line)
            },
        );
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
        )
        .unwrap();
        assert!(sim.state().units().get(unit).is_none() && sim.state().units().get(line).is_none());
        let [unit, line]: [UnitId; 2] = sim.state().diplomacy().levies()[0]
            .units
            .as_slice()
            .try_into()
            .unwrap();
        // Levy exhausts movement on the acquisition turn.
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        for id in [unit, line] {
            {
                state
                    .world_mut(&mut context)
                    .set_unit_movement(id, MovementPoints::from_whole(2));
                state.world_mut(&mut context).set_unit_acted(id, false);
            };
        }
        let mut sim = Simulator::from_snapshot(state);
        let infantry = economy::actions::prepare_upgrade(r, sim.state(), A, line).unwrap();
        assert_eq!(infantry.resource, None);
        let before = sim.state().players().get(A).unwrap().gold;
        let quote = economy::actions::prepare_upgrade(r, sim.state(), A, unit).unwrap();
        assert_eq!(quote.gold_cost_hundredths, gold);
        assert_eq!(quote.resource, Some((ResourceKind::Iron, iron)));
        let local = economy::actions::prepare_upgrade(r, sim.state(), A, own).unwrap();
        assert_eq!(
            local.resource,
            Some((ResourceKind::Iron, if iron == 5 { 20 } else { 10 }))
        );
        sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
            .unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().gold, before - gold);
        assert_eq!(balance(&sim, ResourceKind::Iron), (20 - iron, 20 - iron));
        assert!(!sim.state().diplomacy().is_levied(unit));
        let replacement = *sim.state().players().get(A).unwrap().units.last().unwrap();
        assert!(sim.state().diplomacy().is_levied(replacement));
        // Upgrade initializes an ordinary unit before restoring its levy.
        assert!(sim.state().history().contains(&(
            A,
            c6_sim::state::MomentKey::StrategicUnit(ResourceKind::Iron)
        )));
    }
}
