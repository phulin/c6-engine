use super::*;
use c6_rules::{
    GovernorKind::Victor,
    GovernorPromotion::{Embrasure, GarrisonCommander},
};
use c6_sim::combat::{self, CombatTarget, strikes::Site};
use c6_state::ProductionItem::{Building, District, Unit as Train};

fn victor(w: &mut WorldMut<'_>, city: CityId) {
    super::super::governors::establish(
        w,
        city,
        Victor,
        &[GarrisonCommander, Embrasure],
        Victor.turns_to_establish(),
    );
}

#[test]
fn embrasure_restores_each_site_and_preserves_unspent_shots_across_reload() {
    let (r, i) = stock_rules();
    let (mut sim, (city, fort, target)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        found(w, B, 15);
        w.set_war(A, B, true);
        victor(w, city);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, Building(i.ancient_walls));
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            District {
                kind: i.encampment,
                plot: plot(6),
            },
        );
        let fort = w.state().board().district(plot(6)).unwrap();
        (city, fort, spawn(w, B, i.infantry, 7))
    });
    let city_shot = Command::Combat(CombatOrder::CityStrike { city, target });
    let fort_shot = Command::Combat(CombatOrder::DistrictStrike {
        district: fort,
        target,
    });
    for n in [1, 0] {
        sim.execute(A, city_shot.clone()).unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.own_district_at(plot(5)).unwrap().strikes_remaining, n);
        assert_eq!(v.own_district(fort).unwrap().strikes_remaining, n + 1);
        assert_eq!(sim.state().cities().get(city).unwrap().strikes_remaining, n);
        assert_eq!(
            sim.state().districts().get(fort).unwrap().strikes_remaining,
            n + 1
        );
        let s = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        sim.execute(A, fort_shot.clone()).unwrap();
    }
    for shot in [&city_shot, &fort_shot] {
        assert!(sim.validate(A, shot).is_err());
    }
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    economy::complete_item(r, &mut w, sim.runtime(), city, Building(i.medieval_walls));
    assert_eq!(w.state().cities().get(city).unwrap().strikes_remaining, 0);
    economy::settle_city_activation(r, &mut w, sim.runtime(), city);
    assert_eq!(s.cities().get(city).unwrap().strikes_remaining, 2);
    assert_eq!(s.districts().get(fort).unwrap().strikes_remaining, 2);
}

#[test]
fn walls_activate_only_the_center_until_an_existing_encampment_restores() {
    let (r, i) = stock_rules();
    let (sim, (city, fort, target)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        found(w, B, 15);
        w.set_war(A, B, true);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            District {
                kind: i.encampment,
                plot: plot(6),
            },
        );
        economy::complete_item(r, w, &rt, city, Building(i.ancient_walls));
        let fort = w.state().board().district(plot(6)).unwrap();
        (city, fort, spawn(w, B, i.warrior, 7))
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.forecast_strike(Site::City(city), target).is_some());
    assert!(v.forecast_strike(Site::District(fort), target).is_none());
    let mut s = sim.snapshot();
    economy::settle_city_activation(
        r,
        &mut s.world_mut(&mut DeltaLog::new()),
        sim.runtime(),
        city,
    );
    assert_eq!(s.districts().get(fort).unwrap().strikes_remaining, 1);
}

#[test]
fn strikes_select_the_strongest_visible_defender_and_cannot_shoot_through_a_fort() {
    let (r, i) = stock_rules();
    for protected in [false, true] {
        let (mut sim, (city, fort, weak, strong, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 5);
            let enemy = found(w, B, 9);
            w.set_war(A, B, true);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, w, &rt, city, Building(i.ancient_walls));
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: i.encampment,
                    plot: plot(6),
                },
            );
            if protected {
                w.transfer_territory(enemy, plot(7));
                economy::complete_item(
                    r,
                    w,
                    &rt,
                    enemy,
                    District {
                        kind: i.encampment,
                        plot: plot(7),
                    },
                );
            }
            let fort = w.state().board().district(plot(6)).unwrap();
            let weak = spawn(w, B, i.scout, 7);
            let strong = spawn(w, B, i.warrior, 7);
            w.edit_unit(strong, |u| u.hp = 5);
            (city, fort, weak, strong, spawn(w, B, i.battering_ram, 7))
        });
        for target in [weak, ram, strong] {
            let valid = target == strong && !protected;
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            for site in [Site::City(city), Site::District(fort)] {
                assert_eq!(v.forecast_strike(site, target).is_some(), valid);
            }
            assert_eq!(v.legal_city_strikes(city).contains(&target), valid);
            let shot = Command::Combat(CombatOrder::CityStrike { city, target });
            assert_eq!(sim.validate(A, &shot).is_ok(), valid);
            if valid {
                sim.execute(A, shot).unwrap();
            }
        }
        assert_eq!(sim.state().units().get(weak).unwrap().hp, 100);
        assert_eq!(sim.state().units().get(ram).unwrap().hp, 100);
    }
}

#[test]
fn commander_uses_defending_hex_and_embrasure_grants_one_promotion() {
    let (r, i) = stock_rules();
    let (sim, (city, a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        found(w, B, 15);
        w.set_war(A, B, true);
        victor(w, city);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, Train(i.warrior));
        let a = w.state().players().get(A).unwrap().units[0];
        (city, a, spawn(w, B, i.warrior, 6))
    });
    let unit = sim.state().units().get(a).unwrap();
    assert!(unit.can_promote());
    assert_eq!(unit.xp, unit.xp_for_next_level());
    assert_eq!(sim.state().board().city_owner(plot(6)), Some(city));
    for (hex, expected) in [(6, 25), (7, 20)] {
        assert_eq!(
            combat::evaluate_unit_strength(
                r,
                sim.state(),
                sim.runtime(),
                a,
                true,
                AttackMode::Melee,
                Some(CombatTarget::Unit(b)),
                plot(5),
                plot(hex)
            ),
            expected
        );
    }
}

#[test]
fn foreign_support_on_a_broken_encampment_blocks_advance_without_being_captured() {
    let (_, i) = stock_rules();
    let (mut sim, (site, unit, ram)) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        let city = found(w, B, 7);
        found(w, C, 16);
        w.set_war(A, B, true);
        w.set_war(A, C, true);
        let site = super::ground::fort(w, city);
        w.edit_district(site, |d| d.hp = 1);
        (
            site,
            spawn(w, A, i.infantry, 5),
            spawn(w, C, i.battering_ram, 6),
        )
    });
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Melee,
            plot: plot(6),
        }),
    )
    .unwrap();
    assert!(sim.state().districts().get(site).unwrap().pillaged);
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(5));
    assert_eq!(sim.state().units().get(ram).unwrap().owner, C);
}

#[test]
fn garrison_commander_protects_the_arrival_hex_from_both_batteries() {
    use c6_state::diplomacy::{Deal, Terms};
    for friendly in [false, true] {
        let (r, i) = stock_rules();
        let (mut sim, (city, fort, guard, ram)) = scenario(&[PlayerKind::Major; 3], |w| {
            let city = found(w, A, 5);
            let home = found(w, C, 10);
            found(w, B, 16);
            w.set_met(B, C);
            w.set_war(A, B, true);
            w.set_open_borders(C, B, true);
            if friendly {
                w.add_deal(Deal {
                    from: B,
                    to: C,
                    active: true,
                    expires: 20,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Economic),
                        ..Default::default()
                    },
                });
            }
            w.edit_governors(C, |gov, posts| {
                posts[Victor as usize] = home;
                gov.earned[Victor as usize] = 1 | GarrisonCommander.bit();
                gov.sites.push((Victor, home, Victor.turns_to_establish()));
            });
            w.claim_plot_for_city(home, plot(7));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, w, &rt, city, Building(i.ancient_walls));
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: i.encampment,
                    plot: plot(6),
                },
            );
            let fort = w.state().board().district(plot(6)).unwrap();
            w.player_mut(A).unwrap().set_highest_ranged_strength(35);
            let guard = spawn(w, B, i.warrior, 8);
            let ram = spawn(w, B, i.battering_ram, 8);
            spawn(w, B, i.scout, 4);
            w.link_escort(guard, ram);
            w.set_active_player(B);
            (city, fort, guard, ram)
        });
        let sites = [(Site::City(city), plot(5)), (Site::District(fort), plot(6))];
        let v = PlayerView::from_simulator(&sim, B).unwrap();
        let forecasts = sites.map(|(_, p)| {
            assert!(v.projected_site_return_at(ram, p, plot(7)).is_none());
            let f = v.projected_site_return_at(guard, p, plot(7)).unwrap();
            assert_eq!(f.defender_strength, if friendly { 25 } else { 20 });
            f
        });
        sim.execute(
            B,
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(7),
            }),
        )
        .unwrap();
        let saved = bincode::serialize(sim.state()).unwrap();
        let sim = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap())
            .with_runtime_verification(true);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        for ((site, _), expected) in sites.into_iter().zip(forecasts) {
            assert_eq!(v.forecast_strike(site, guard), Some(expected));
            assert!(v.forecast_strike(site, ram).is_none());
        }
    }
}
