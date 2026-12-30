//! Civilian infrastructure on the standard Duel, including opening order.
use super::*;
use crate::ProgressionOrder::{AppointGovernor, AssignGovernor};
use crate::state::governors::GovernorEvent::{Established, Recovered};
use c6_core::{DistrictKind, UnitKind};
use c6_rules::GovernorKind::{Magnus, Pingala, Reyna};

fn activate(s: &GameState) -> (Simulator, Vec<GameEvent>) {
    let run = |state| {
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let mut events = vec![];
        sim.finish_activation(ROME);
        events.extend(sim.runtime_mut().take_events());
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
        (sim, events)
    };
    let saved = serde_json::to_vec(s).unwrap();
    let (sim, events) = run(s.clone());
    let (restored, replay) = run(serde_json::from_slice(&saved).unwrap());
    assert_eq!(events, replay);
    assert_eq!(sim.state(), restored.state());
    (sim, events)
}

#[test]
fn simultaneous_postings_and_recovery_follow_appointments_across_a_chamber_repair() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    let away = found(&mut w, center, 5);
    let chamber = building("gov_tall");
    district(&mut w, home, r.building(chamber).district);
    w.add_city_building(home, chamber);
    w.pillage_building(home, chamber);
    w.player_mut(CHINA).unwrap().set_governor_titles(3);
    let mut s = orders(s, &[(home, RepairBuilding(chamber))]);
    s.world_mut(&mut context).set_active_player(CHINA);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for governor in [Reyna, Pingala, Magnus] {
        sim.execute(CHINA, Command::Progression(AppointGovernor { governor }))
            .unwrap();
    }
    for (governor, city) in [(Pingala, home), (Magnus, home), (Reyna, away)] {
        sim.execute(
            CHINA,
            Command::Progression(AssignGovernor { governor, city }),
        )
        .unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(ROME);
    // A previously visited city retains its own counters. They need not
    // be stored in the order in which the governors were appointed.
    w.edit_governors(CHINA, |g, _| {
        g.sites = vec![(Magnus, home, 4), (Reyna, away, 4)];
        g.neutralized[Pingala as usize] = 1;
    });
    let (sim, events) = activate(&s);
    let changed: Vec<_> = events
        .into_iter()
        .filter_map(|event| match event {
            GameEvent::GovernorChanged {
                player: CHINA,
                event,
            } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        changed,
        [
            Established(Reyna, away),
            Recovered(Pingala),
            Established(Magnus, home)
        ]
    );
    assert!(
        sim.state()
            .cities()
            .get(home)
            .unwrap()
            .has_operating_building(chamber)
    );
    for id in [home, away] {
        assert_eq!(
            economy::city_housing(r, sim.state(), id),
            economy::city_housing(r, &s, id) + 4
        );
        assert_eq!(
            economy::city_net_amenities(r, sim.state(), id),
            economy::city_net_amenities(r, &s, id) + 2
        );
    }
}

#[test]
fn retainers_and_martial_law_follow_operating_defenses_and_based_aircraft() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let town = found(&mut w, site, 5);
    let center = w.state().cities().get(town).unwrap().plot;
    w.edit_city(town, |c| c.occupied = true);
    let fort = district(&mut w, town, DistrictKind::Encampment);
    let plot = w.state().districts().get(fort).unwrap().plot;
    policy(&mut w, "retainers");
    let net = |s: &GameState| economy::city_net_amenities(r, s, town);
    let rate = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            town,
        )
    };
    let (base, pressure) = (net(w.state()), rate(w.state()));
    let guard = spawn_unit(&mut w, CHINA, UnitKind::Archer, plot, None);
    assert_eq!(net(w.state()), base + 1);
    let guarded = rate(w.state());
    assert_eq!(guarded, pressure + 11 * 256);
    w.edit_district(fort, |d| d.pillaged = true);
    assert_eq!((net(w.state()), rate(w.state())), (base, pressure));
    w.player_mut(CHINA)
        .unwrap()
        .insert_tech(r.district(DistrictKind::Encampment).prereq_tech.unwrap());
    let s = orders(s, &[(town, RepairDistrict(fort))]);
    let (sim, _) = activate(&s);
    let mut s = sim.snapshot();
    assert!(!s.districts().get(fort).unwrap().pillaged);
    let mut w = s.world_mut(&mut context);
    assert_eq!(net(w.state()), base + 1);
    w.remove_unit(guard);
    assert_eq!(net(w.state()), base);
    spawn_unit(&mut w, CHINA, UnitKind::Fighter, center, None);
    assert_eq!(net(w.state()), base + 1);
    assert_eq!(rate(w.state()), guarded);
}

#[test]
fn statue_guarantees_loyalty_after_growth_even_with_an_unseen_rival() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let remote = found(&mut w, site, 5);
    lifecycle::ownership::transfer(&mut w, remote, ROME, 100);
    w.set_met(ROME, CHINA);
    w.edit_city(home, |c| {
        c.food_stored = 1499;
        c.set_loyalty_q8(60 * 256);
    });
    let target = w.state().cities().get(remote).unwrap().plot;
    w.update_player_sight(CHINA, |p, _, _| {
        p.visible.remove(target.index());
    });
    let Wonder { kind, plot } = wonder(&mut w, home, "statue_liberty") else {
        unreachable!()
    };
    w.set_terrain(plot, c6_rules::Terrain::Coast, false);
    use crate::diplomacy::loyalty::LoyaltyTrend;
    economy::complete_item(&mut w, home, Wonder { kind, plot });
    let trend = |s: &GameState| s.cities().get(home).unwrap().identity.trend;
    assert_eq!(trend(w.state()), LoyaltyTrend::Stable);
    assert_eq!(w.state().cities().get(home).unwrap().loyalty_q8(), 60 * 256);
    for population in [6, 8] {
        w.edit_city(remote, |c| c.population = population);
        let f = replay(w.state());
        let a = &f.activation[0];
        assert_eq!((a.population, a.loyalty_q8), (2, 100 * 256));
        economy::wonders::set_damage(&mut w, plot, true);
        assert_ne!(trend(w.state()), LoyaltyTrend::Stable);
        assert!(
            power::forecast(
                crate::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                CHINA,
                None
            )
            .is_none()
        );
        economy::wonders::set_damage(&mut w, plot, false);
        assert_eq!(trend(w.state()), LoyaltyTrend::Stable);
    }
}

#[test]
fn neighborhood_repairs_restore_food_and_mall_amenities_at_the_source_power_level() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    let away = found(&mut w, center, 5);
    let market = building("food_market");
    let mall = building("shopping_mall");
    let hydro = building("hydroelectric_dam");
    for (city, building) in [(home, market), (away, mall)] {
        district(&mut w, city, r.building(building).district);
        district(&mut w, city, r.building(hydro).district);
        w.add_city_building(city, hydro);
        w.add_city_building(city, building);
        w.pillage_building(city, building);
    }
    w.player_mut(CHINA)
        .unwrap()
        .insert_tech(r.building(market).prereq_tech.unwrap());
    w.player_mut(CHINA)
        .unwrap()
        .insert_civic(r.building(mall).prereq_civic.unwrap());
    let s = orders(
        s,
        &[(home, RepairBuilding(market)), (away, RepairBuilding(mall))],
    );
    let mut dark = s.clone();
    for id in [home, away] {
        dark.world_mut(&mut context).pillage_building(id, hydro);
    }
    for (s, power) in [(&s, 1), (&dark, 0)] {
        let f = replay(s);
        let [a, b] = f.activation.as_slice() else {
            unreachable!()
        };
        assert_eq!(a.completed, Some(RepairBuilding(market)));
        assert_eq!(b.completed, Some(RepairBuilding(mall)));
        let food = economy::growth_forecast(r, s, home).unwrap().surplus_q8;
        // TurnManager credits growth before refreshing demand. Repair
        // restores the building while the pillaged load list is in use.
        assert_eq!(a.food_change_q8, food + 6 * 256);
        let mut immediate = s.clone();
        let mut w = immediate.world_mut(&mut context);
        for (city, k) in [(home, market), (away, mall)] {
            economy::complete_item(&mut w, city, RepairBuilding(k));
            assert_eq!(w.state().cities().get(city).unwrap().required_power(r), 0);
        }
        let check = |state: &GameState, powered: i32| {
            assert_eq!(
                economy::building_output(r, state, home, market)
                    .unwrap()
                    .food,
                400 + 200 * powered
            );
            assert_eq!(
                economy::city_net_amenities(r, state, away) - b.before_production.amenities,
                1 + powered
            );
        };
        check(w.state(), 1);
        power::settle(&mut w, CHINA);
        check(w.state(), power);
        assert_eq!(
            f.cities[1].amenities - b.before_production.amenities,
            1 + power
        );
        for panel in &f.cities {
            assert_eq!((panel.required, panel.missing), (1, (1 - power) as u16));
        }
    }
}

#[test]
fn civic_cards_stadium_repair_exports_only_regional_entertainment() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ec = district(&mut w, home, DistrictKind::EntertainmentComplex);
    let venue = w.state().districts().get(ec).unwrap().plot;
    let away = found(&mut w, venue, 6);
    let stadium = building("stadium");
    for k in [building("arena"), building("zoo"), stadium] {
        w.add_city_building(home, k);
    }
    w.player_mut(CHINA)
        .unwrap()
        .insert_civic(r.building(stadium).prereq_civic.unwrap());
    let totals = |s: &GameState| [home, away].map(|id| economy::city_net_amenities(r, s, id));
    let [local, remote] = totals(w.state());
    policy(&mut w, "sports_media");
    assert_eq!(totals(w.state()), [local + 1, remote]);
    w.pillage_building(home, stadium);
    assert_eq!(totals(w.state()), [local - 1, remote - 1]);
    let s = orders(s, &[(home, RepairBuilding(stadium))]);
    let (sim, _) = activate(&s);
    assert_eq!(totals(sim.state()), [local + 1, remote]);
}

#[test]
fn civic_cards_colonial_offices_and_gardens_stack_before_loyalty_and_housing() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let town = found(&mut w, site, 5);
    let center = w.state().cities().get(town).unwrap().plot;
    let origin = w
        .state()
        .players()
        .get(CHINA)
        .unwrap()
        .home_continent
        .unwrap();
    w.set_continent(center, origin.wrapping_add(1));
    let garden = r
        .wonders
        .iter()
        .find(|d| d.key == "hanging_gardens")
        .unwrap()
        .kind;
    let plot = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&q| !w.state().board().has_structure(q))
        .unwrap();
    w.complete_wonder(garden, home, plot);
    w.add_city_building(town, c6_core::BuildingKind::Granary);
    w.edit_city(town, |c| {
        c.set_loyalty_q8(65 * 256);
        c.occupied = true;
    });
    let growth = |s: &GameState, id| economy::growth_forecast(r, s, id).unwrap();
    let pressure = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            town,
        )
    };
    let initial = growth(w.state(), town);
    assert!(initial.surplus_q8 > 0);
    let home_growth = growth(w.state(), home);
    let loyalty = pressure(w.state());
    let net = economy::city_net_amenities(r, w.state(), town);
    let base = 256 + economy::amenity_modifiers(net).0 * 256 / 100;
    let change = |ticks: i32| initial.surplus_q8 * i64::from((base + ticks) * 75 / 100) >> 8;
    assert_eq!(initial.change_q8, change(38));
    policy(&mut w, "colonial_offices");
    assert_eq!(growth(w.state(), home), home_growth);
    assert_eq!(pressure(w.state()), loyalty + 3 * 256);
    assert_eq!(growth(w.state(), town).change_q8, change(76));
    economy::wonders::set_damage(&mut w, plot, true);
    assert_eq!(growth(w.state(), town).change_q8, change(37));
    economy::wonders::set_damage(&mut w, plot, false);
    assert_eq!(replay(w.state()).activation[1].food_change_q8, change(75));
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "colonial_offices")
        .unwrap()
        .kind;
    crate::progression::government::retract_policy_modifiers(&mut w, CHINA, card);
    let index = w
        .state()
        .players()
        .get(CHINA)
        .unwrap()
        .active_policies
        .iter()
        .position(|&k| k == card)
        .unwrap();
    w.player_mut(CHINA).unwrap().remove_policy(index);
    assert_eq!(growth(w.state(), town).change_q8, change(36));
    assert_eq!(w.state().cities().get(town).unwrap().growth_rounding_q8, -2);
    assert_eq!(w.state().cities().get(home).unwrap().growth_rounding_q8, -1);
}

#[test]
fn civic_cards_automated_workforce_charges_the_entire_empire_for_project_production() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let town = found(&mut w, site, 5);
    district(&mut w, home, DistrictKind::EntertainmentComplex);
    let project = Project(
        r.projects
            .iter()
            .find(|p| p.key == "bread_and_circuses")
            .unwrap()
            .kind,
    );
    let mut s = orders(s, &[(home, project)]);
    let mut w = s.world_mut(&mut context);
    w.edit_city(home, |c| {
        c.queue[0].progress = 0;
        c.production_overflow = 0;
    });
    let net = |s: &GameState| [home, town].map(|id| economy::city_net_amenities(r, s, id));
    let [a, b] = net(w.state());
    policy(&mut w, "automated_workforce");
    assert_eq!(net(w.state()), [a - 1, b - 1]);
    assert_eq!(economy::credit_production(&mut w, home, 100), None);
    let order = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!(
        i64::from(order.progress) * 64 + i64::from(order.fraction),
        307 * 25
    );
}

#[test]
fn retainers_priority_does_not_create_a_martial_law_defender() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = w.state().cities().get(home).unwrap().plot;
    let town = found(&mut w, site, 5);
    let center = w.state().cities().get(town).unwrap().plot;
    policy(&mut w, "retainers");
    let net = |s: &GameState| economy::city_net_amenities(r, s, town);
    let base = net(w.state());
    let apostle = spawn_unit(&mut w, CHINA, UnitKind::Apostle, site, None);
    let mut sim = Simulator::from_snapshot(s);
    sim.world_mut().move_unit(apostle, center);

    assert_eq!(net(sim.state()), base + 1);
    let rate = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            town,
        )
    };
    let before = rate(sim.state());
    sim.world_mut().edit_city(town, |c| c.occupied = true);
    assert_eq!(rate(sim.state()), before);
    let mut w = sim.world_mut();
    spawn_unit(&mut w, CHINA, UnitKind::Warrior, site, None);

    assert_eq!(net(sim.state()), base);
}
