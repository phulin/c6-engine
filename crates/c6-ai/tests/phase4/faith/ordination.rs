//! Directed checkpoints on the default map, including purchases after
//! conquest and mixed religious and military layers at the frontier.
use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::{GovernorKind, GovernorPromotion, UnitClass};
use c6_sim::combat::occupation::Action as Occupation;

fn purchase(city: CityId, unit: UnitKind) -> Command {
    Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Faith,
        city,
        item: c6_sim::state::ProductionItem::Unit(unit),
    })
}

fn quote(sim: &Simulator, city: CityId, kind: UnitKind) -> Option<economy::ReligiousPurchase> {
    let v = PlayerView::from_simulator(sim, A).unwrap();
    let q = c6_sim::economy::religious_purchase(sim.rules(), sim.state(), A, city, kind);
    assert_eq!(
        q.map(|q| q.faith_hundredths),
        v.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(kind),
            c6_sim::economy::Currency::Faith
        )
    );
    let valid = sim.validate(A, &purchase(city, kind));
    assert_eq!(
        valid.is_ok(),
        q.is_some_and(|q| q.affordable),
        "{valid:?} {q:?}"
    );
    q
}

fn recruit(sim: &mut Simulator, city: CityId, kind: UnitKind) -> UnitId {
    let before = sim.state().players().get(A).unwrap().faith;
    let q = quote(sim, city, kind).unwrap();
    replay(sim, purchase(city, kind));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(before - p.faith, q.faith_hundredths);
    let id = *p.units.last().unwrap();
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(
        (u.plot, u.religion, u.charges),
        (q.plot, Some(q.religion), q.charges)
    );
    assert_eq!(u.promotions, q.granted);
    assert_eq!(
        if u.can_promote() {
            1 + sim.state().unit_grants(id).stored_promotions
        } else {
            0
        },
        q.promotions
    );
    id
}

#[test]
fn prerequisite_damage_center_fallback_and_repairs_are_independent() {
    let r = stock_rules();
    let inquisitor = r
        .units
        .iter()
        .find(|u| u.flags.requires_inquisition)
        .unwrap()
        .kind;
    let guru = r.units.iter().find(|u| u.religious_heal > 0).unwrap().kind;
    for (shrine, temple, district, enemy) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
        (true, true, true, false),
    ] {
        let (mut sim, city) = position(|w, city, _, _, _| {
            if shrine {
                w.pillage_building(city, BuildingKind::Shrine);
            }
            if temple {
                w.pillage_building(city, BuildingKind::Temple);
            }
            if district {
                let d = w.state().board().district(SITE).unwrap();
                w.edit_district(d, |d| d.pillaged = true);
            }
            if enemy {
                w.set_war(A, B, true);
                spawn_at(w, B, UnitKind::Warrior, SITE);
            }
            city
        });
        let before = sim.snapshot();
        assert_eq!(quote(&sim, city, UnitKind::Missionary).is_some(), !shrine);
        for k in [UnitKind::Apostle, guru] {
            assert_eq!(quote(&sim, city, k).is_some(), !temple);
        }
        assert_eq!(quote(&sim, city, inquisitor), None);
        assert_eq!(sim.state(), &before);
        if !shrine || !temple {
            let k = if shrine {
                UnitKind::Apostle
            } else {
                UnitKind::Missionary
            };
            let id = recruit(&mut sim, city, k);
            assert_eq!(
                sim.state().units().get(id).unwrap().plot,
                if district || enemy { EAST } else { SITE }
            );
            if district || enemy {
                assert!(quote(&sim, city, UnitKind::Apostle).is_none());
            }
        }
        let mut s = before;
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        if district {
            let d = w.state().board().district(SITE).unwrap();
            economy::complete_item(&mut w, city, ProductionItem::RepairDistrict(d));
        }
        for (k, damaged) in [
            (BuildingKind::Shrine, shrine),
            (BuildingKind::Temple, temple),
        ] {
            if damaged {
                economy::complete_item(&mut w, city, ProductionItem::RepairBuilding(k));
            }
        }
        w.edit_player(A, |player| player.launched_inquisition = true);
        let mut repaired = Simulator::from_snapshot(s);
        for k in [UnitKind::Apostle, guru, inquisitor, UnitKind::Missionary] {
            assert_eq!(
                quote(&repaired, city, k).unwrap().plot,
                if enemy { EAST } else { SITE }
            );
        }
        recruit(&mut repaired, city, inquisitor);
    }
}

#[test]
fn occupied_holy_city_keeps_its_majority_but_uses_buyers_discounts_and_promotion_grants() {
    let r = stock_rules();
    let (mut sim, (city, faith)) = position(|w, _, china, ours, theirs| {
        w.edit_religion(ours, |f| f.enhancer = Some(belief("holy_order")));
        // Both capitals fell. Keep Qin alive and neither player in control
        // of all original capitals through the second order.
        let rome = w.state().religions().get(ours).unwrap().holy_city;
        w.transfer_city(rome, B);
        w.edit_city(rome, |c| c.found_religion(theirs));
        w.transfer_city(china, A);
        w.edit_city(china, |c| c.occupied = true);
        let g = GovernorKind::Moksha;
        w.edit_governors(A, |gov, posts| {
            posts[g as usize] = china;
            gov.earned[g as usize] = 1 | GovernorPromotion::PatronSaint.bit();
            gov.sites.push((g, china, g.turns_to_establish()));
        });
        let wonder = r
            .wonders
            .iter()
            .find(|d| d.key == "mont_st_michel")
            .unwrap();
        w.complete_wonder(wonder.kind, china, PlotId::new(495));
        w.add_city_building(china, r.belief(belief("mosque")).worship_building.unwrap());
        (china, theirs)
    });
    let before = sim.state().rng().gameplay.call_count();
    let q = quote(&sim, city, UnitKind::Apostle).unwrap();
    assert_eq!(
        (q.faith_hundredths, q.religion, q.charges, q.promotions),
        (28000, faith, 4, 2)
    );
    assert!(q.granted.contains(promotion("martyr").index()));
    assert!(!q.unlimited_choices);
    assert!(
        c6_sim::economy::religious_purchase(sim.rules(), sim.state(), B, city, UnitKind::Apostle)
            .is_none()
    );
    let a = recruit(&mut sim, city, UnitKind::Apostle);
    assert_eq!(sim.state().rng().gameplay.call_count() - before, 9);
    assert!(
        sim.state()
            .units()
            .get(a)
            .unwrap()
            .promotion_choices
            .is_some()
    );
    assert_eq!(
        quote(&sim, city, UnitKind::Apostle)
            .unwrap()
            .faith_hundredths,
        30000
    );
    let m = recruit(&mut sim, city, UnitKind::Missionary);
    assert_eq!(sim.state().units().get(m).unwrap().plot, PlotId::new(494));
    assert!(quote(&sim, city, UnitKind::Missionary).is_none());
    assert_eq!(sim.state().rng().gameplay.call_count() - before, 9);
}

#[test]
fn domestic_purge_and_foreign_spread_preserve_fractional_pressure_and_retire_on_last_charge() {
    let r = stock_rules();
    let inquisitor = r
        .units
        .iter()
        .find(|u| u.flags.requires_inquisition)
        .unwrap()
        .kind;
    for kind in [inquisitor, UnitKind::Missionary, UnitKind::Apostle] {
        let purge = kind == inquisitor;
        let (mut sim, (id, city, ours, theirs)) = position(|w, ostia, china, ours, theirs| {
            w.set_war(A, B, true);
            let city = if purge { ostia } else { china };
            w.edit_city(city, |c| c.add_pressure_q8(theirs, 101 * 256 + 1));
            let plot = if purge { SITE } else { PlotId::new(495) };
            let id = religious(w, A, kind, plot, ours, 51);
            w.edit_unit(id, |u| {
                u.charges = 1;
                if r.unit(kind).promotion_class == UnitClass::Apostle {
                    for key in ["translator", "proselytizer"] {
                        u.promotions.insert(promotion(key).index());
                    }
                }
            });
            (id, city, ours, theirs)
        });
        let q = c6_sim::progression::religion::forecast_spread(sim.rules(), sim.state(), A, id)
            .unwrap();
        let old = sim.state().cities().get(city).unwrap();
        let rival = old.pressure_q8(theirs);
        let previous = old.pressure_q8(ours);
        let kept =
            (i64::from(rival) * if kind == UnitKind::Missionary { 90 } else { 25 } / 100) as i32;
        let added = if purge {
            101
        } else if kind == UnitKind::Apostle {
            513
        } else {
            151
        };
        assert_eq!(q.added_q8, added * 256);
        assert_eq!(q.removed_q8, i64::from(rival - kept));
        assert_eq!(q.charges_remaining, 0);
        let remove = Command::Religion(ReligionOrder::RemoveHeresy { inquisitor: id });
        assert!(
            sim.validate(A, &if purge { spread(id) } else { remove.clone() })
                .is_err()
        );
        replay(&mut sim, if purge { remove } else { spread(id) });
        assert!(sim.state().units().get(id).is_none());
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            (c.pressure_q8(theirs), c.pressure_q8(ours)),
            (kept, previous + q.added_q8)
        );
        assert_eq!(
            (c.followers(ours), c.majority_religion()),
            (q.followers, q.majority)
        );
    }
}

#[test]
fn barbarian_condemnation_removes_the_carried_faith_without_martyrdom_or_winning_pressure() {
    for isolated in [true, false] {
        let (mut sim, (unit, victim, city, ours, theirs)) = position(|w, city, _, ours, theirs| {
            let barb = w
                .state()
                .players()
                .iter()
                .find(|(_, p)| p.kind == PlayerKind::Barbarian)
                .unwrap()
                .0;
            let victim = religious(w, A, UnitKind::Apostle, SITE, theirs, 100);
            w.edit_unit(victim, |u| {
                u.promotions.insert(promotion("martyr").index());
            });
            let unit = spawn_at(w, barb, UnitKind::Warrior, SITE);
            w.edit_religion(if isolated { theirs } else { ours }, |f| {
                f.enhancer = Some(belief("monastic_isolation"))
            });
            w.edit_city(city, |c| c.add_religion_pressure(theirs, 150));
            w.set_active_player(barb);
            (unit, victim, city, ours, theirs)
        });
        let before = sim.state().cities().get(city).unwrap().pressure_q8(ours);
        replay(
            &mut sim,
            Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn)),
        );
        let city = sim.state().cities().get(city).unwrap();
        assert!(sim.state().units().get(victim).is_none());
        assert_eq!(
            city.pressure_q8(theirs),
            if isolated { 150 * 256 } else { 25 * 256 }
        );
        assert_eq!(city.pressure_q8(ours), before);
        assert!(sim.state().cities().iter().all(|(_, c)| c.works.is_empty()));
    }
}

#[test]
fn religious_unity_updates_rewards_and_future_ordination_without_redrawing_existing_choices() {
    use c6_rules::CityState;
    let r = stock_rules();
    for minor in [CityState::Yerevan, CityState::Fez] {
        let (mut sim, (home, missionary, inq)) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                let home = found(w, A, 2);
                found(w, B, 19);
                found(w, C, 10);
                w.edit_player(C, |player| player.city_state = Some(minor));
                w.set_met(A, C);
                w.add_envoys(A, C, 2);
                let faith = w.insert_religion(c6_sim::state::Religion {
                    id: ReligionId::NONE,
                    founder: A,
                    holy_city: home,
                    founder_belief: belief("religious_unity"),
                    follower_belief: c6_core::BeliefId::WorkEthic,
                    enhancer: None,
                    worship: None,
                });
                economy::complete_item(
                    w,
                    home,
                    ProductionItem::District {
                        kind: c6_core::DistrictKind::HolySite,
                        plot: plot(3),
                    },
                );
                w.add_city_building(home, BuildingKind::Shrine);
                w.add_city_building(home, BuildingKind::Temple);
                w.edit_player(A, |player| player.set_faith(100000));
                let missionary = religious(w, A, UnitKind::Missionary, plot(9), faith, 100);
                let inq = religious(
                    w,
                    A,
                    r.units
                        .iter()
                        .find(|u| u.flags.requires_inquisition)
                        .unwrap()
                        .kind,
                    plot(11),
                    faith,
                    100,
                );
                (home, missionary, inq)
            },
        );
        assert!(
            c6_sim::progression::religion::forecast_spread(sim.rules(), sim.state(), A, inq)
                .is_none()
        );
        assert!(
            sim.validate(
                A,
                &Command::Religion(ReligionOrder::RemoveHeresy { inquisitor: inq })
            )
            .is_err()
        );
        assert!(
            !quote(&sim, home, UnitKind::Apostle)
                .unwrap()
                .unlimited_choices
        );
        let old = recruit(&mut sim, home, UnitKind::Apostle);
        let proposal = sim
            .state()
            .units()
            .get(old)
            .unwrap()
            .promotion_choices
            .unwrap();
        replay(&mut sim, spread(missionary));
        assert_eq!(sim.state().suzerain(C), Some(A));
        assert_eq!(
            sim.state().players().get(A).unwrap().science_overflow,
            if minor == CityState::Fez { 2000 } else { 0 }
        );
        let before = sim.state().rng().gameplay.call_count();
        let all = minor == CityState::Yerevan;
        assert_eq!(
            quote(&sim, home, UnitKind::Apostle)
                .unwrap()
                .unlimited_choices,
            all
        );
        let new = recruit(&mut sim, home, UnitKind::Apostle);
        assert_eq!(
            sim.state()
                .units()
                .get(new)
                .unwrap()
                .promotion_choices
                .is_none(),
            all
        );
        assert_eq!(
            sim.state().rng().gameplay.call_count() - before,
            if all { 0 } else { 9 }
        );
        assert_eq!(
            sim.state().units().get(old).unwrap().promotion_choices,
            Some(proposal)
        );
    }
}
