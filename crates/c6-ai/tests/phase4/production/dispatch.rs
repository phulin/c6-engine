use super::*;
use c6_core::BuildingKind;
use c6_core::{ResourceKind, UnitKind};
use c6_rules::GovernorPromotion;

fn station(w: &mut WorldMut<'_>, city: CityId, x: u32, kind: BuildingKind) {
    economy::complete_item(
        w,
        city,
        District {
            kind: c6_core::DistrictKind::IndustrialZone,
            plot: plot(x),
        },
    );
    w.add_city_building(city, BuildingKind::Factory);
    economy::complete_item(w, city, Building(kind));
}

#[test]
fn resource_priority_uses_output_then_unreserved_stock_then_extraction_then_collection_order() {
    let r = stock_rules();
    for (coal, oil, extract, reserve, expected) in [
        (1, 1, false, false, ResourceKind::Oil),
        (2, 1, false, false, ResourceKind::Coal),
        (1, 2, true, false, ResourceKind::Oil),
        (2, 2, true, false, ResourceKind::Coal),
        (2, 2, true, true, ResourceKind::Coal),
        (2, 2, false, true, ResourceKind::Coal),
    ] {
        let (sim, _) = setup(|w, city| {
            let other = found(w, A, 8);
            station(w, city, 3, BuildingKind::CoalPowerPlant);
            station(w, other, 7, BuildingKind::OilPowerPlant);
            if extract {
                w.set_resource(plot(2), ResourceKind::Coal);
            }
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(r.resource(ResourceKind::Coal).reveal_tech.unwrap());
            p.strategic_stock_mut()[ResourceKind::Coal.index()] = coal;
            p.strategic_stock_mut()[ResourceKind::Oil.index()] = oil;
            if reserve {
                p.change_reserved_resource(
                    ResourceKind::Oil,
                    i32::from(r.unit(UnitKind::Infantry).resource_cost),
                );
            }
            economy::power::settle(w, A);
        });
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.power_fuel, [(expected, 1)]);
        assert_eq!(
            sim.state().climate().power_emissions,
            r.resource(expected).co2_per_resource
        );
        assert!(
            p.cities
                .iter()
                .all(|&id| sim.state().cities().get(id).unwrap().fully_powered(r))
        );
    }
}

#[test]
fn high_output_beats_large_stock_and_the_activation_replays_after_reload() {
    let r = stock_rules();
    let (mut sim, _) = setup(|w, city| {
        let other = found(w, A, 8);
        station(w, city, 3, BuildingKind::CoalPowerPlant);
        station(w, other, 7, BuildingKind::NuclearPowerPlant);
        let mut p = w.player_mut(A).unwrap();
        p.strategic_stock_mut()[ResourceKind::Coal.index()] = 40;
        p.strategic_stock_mut()[ResourceKind::Uranium.index()] = 1;
        w.set_active_player(B);
        let mut p = w.player_mut(B).unwrap();
        p.set_current_tech(Some(c6_core::TechKind::Rocketry));
        p.set_current_civic(Some(r.civics.last().unwrap().kind));
        let capital = p.capital;
        w.edit_city(capital, |c| {
            c.queue.push(c6_sim::state::ProductionOrder {
                item: Train(UnitKind::Warrior),
                cost: 100_000,
                progress: 0,
                fraction: 0,
            })
        });
    });
    let checkpoint = serde_json::to_vec(sim.state()).unwrap();
    let mut restored = Simulator::from_snapshot(serde_json::from_slice(&checkpoint).unwrap())
        .with_runtime_verification(true);
    for game in [&mut sim, &mut restored] {
        let report = game.execute(B, Command::EndTurn).unwrap();
        assert!(
            !report
                .events
                .iter()
                .any(|e| matches!(e, c6_sim::GameEvent::ResourceConsumed { player: A, .. }))
        );
        let p = game.state().players().get(A).unwrap();
        assert_eq!(p.power_fuel, [(ResourceKind::Uranium, 1)]);
        assert_eq!(p.strategic_amount(ResourceKind::Coal), 40);
        assert_eq!(game.state().climate().power_emissions, 768);
        assert!(
            p.cities
                .iter()
                .all(|&id| game.state().cities().get(id).unwrap().fully_powered(r))
        );
    }
    assert!(sim.state() == restored.state());
}

#[test]
fn plant_supplies_host_first_and_the_last_units_of_power_reach_only_in_range_cities() {
    let (sim, (first, host, far)) = scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 2);
        let host = found(w, A, 9);
        let far = found(w, A, 15);
        found(w, B, 21);
        station(w, host, 8, BuildingKind::OilPowerPlant);
        w.add_city_building(first, BuildingKind::ResearchLab);
        w.add_city_building(far, BuildingKind::Factory);
        w.player_mut(A).unwrap().strategic_stock_mut()[ResourceKind::Oil.index()] = 1;
        economy::power::settle(w, A);
        (first, host, far)
    });
    let supplied = |id| sim.state().cities().get(id).unwrap().power_supplied;
    assert_eq!((supplied(first), supplied(host), supplied(far)), (2, 2, 0));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(A).unwrap().strategic_stock_mut()[ResourceKind::Oil.index()] = 2;
    economy::power::settle(&mut w, A);
    assert_eq!(w.state().cities().get(first).unwrap().power_supplied, 3);
    assert_eq!(w.state().cities().get(far).unwrap().power_supplied, 0);
}

#[test]
fn industrialist_applies_at_the_destination_and_only_to_new_fuel() {
    for (host_bonus, established, expected) in
        [(false, true, 5), (true, true, 4), (false, false, 4)]
    {
        let (sim, (host, remote)) = scenario(&[PlayerKind::Major; 2], |w| {
            let host = found(w, A, 2);
            let remote = found(w, A, 8);
            found(w, B, 17);
            station(w, host, 3, BuildingKind::CoalPowerPlant);
            // Only the remote city needs power.
            w.pillage_building(host, BuildingKind::Factory);
            w.add_city_building(remote, BuildingKind::Factory);
            w.add_city_building(remote, BuildingKind::ResearchLab);
            let city = if host_bonus { host } else { remote };
            let promotion = GovernorPromotion::Industrialist;
            let g = promotion.governor();
            w.edit_governors(A, |gov, assignments| {
                gov.earned[g as usize] = 1 | promotion.bit();
                assignments[g as usize] = city;

                gov.sites
                    .push((g, city, g.turns_to_establish() - u8::from(!established)));
            });
            let mut p = w.player_mut(A).unwrap();
            p.strategic_stock_mut()[ResourceKind::Coal.index()] = 1;
            economy::power::settle(w, A);
            (host, remote)
        });
        assert_eq!(sim.state().cities().get(host).unwrap().power_supplied, 0);
        assert_eq!(
            sim.state().cities().get(remote).unwrap().power_supplied,
            expected
        );
    }
}

#[test]
fn same_fuel_plants_dispatch_in_city_order_even_when_the_newer_plant_has_a_lower_plot_index() {
    let (sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 13);
        let second = found(w, A, 2);
        found(w, B, 21);
        station(w, first, 12, BuildingKind::CoalPowerPlant);
        station(w, second, 3, BuildingKind::CoalPowerPlant);
        w.player_mut(A).unwrap().strategic_stock_mut()[ResourceKind::Coal.index()] = 1;
        economy::power::settle(w, A);
        (first, second)
    });
    assert_eq!(sim.state().cities().get(first).unwrap().power_supplied, 2);
    assert_eq!(sim.state().cities().get(second).unwrap().power_supplied, 0);
}

#[test]
fn regional_surplus_is_reused_before_converting_with_the_recipients_bonus() {
    let (sim, (first, host, last)) = scenario(&[PlayerKind::Major; 2], |w| {
        let first = found(w, A, 2);
        let host = found(w, A, 7);
        let last = found(w, A, 12);
        found(w, B, 20);
        station(w, host, 8, BuildingKind::CoalPowerPlant);
        w.add_city_building(first, BuildingKind::ResearchLab);
        w.add_city_building(last, BuildingKind::Factory);
        w.add_city_building(last, BuildingKind::ResearchLab);
        let promotion = GovernorPromotion::Industrialist;
        let g = promotion.governor();
        w.edit_governors(A, |gov, assignments| {
            gov.earned[g as usize] = 1 | promotion.bit();
            assignments[g as usize] = first;
            gov.sites.push((g, first, g.turns_to_establish()));
        });
        let mut p = w.player_mut(A).unwrap();
        p.strategic_stock_mut()[ResourceKind::Coal.index()] = 2;
        economy::power::settle(w, A);
        (first, host, last)
    });
    // Four power at home leaves two. The next city uses both, then
    // converts its own five and passes the remaining four to the last.
    let supplied = |id| sim.state().cities().get(id).unwrap().power_supplied;
    assert_eq!((supplied(first), supplied(host), supplied(last)), (3, 2, 4));
    assert_eq!(
        sim.state().players().get(A).unwrap().power_fuel,
        [(ResourceKind::Coal, 2)]
    );
    assert_eq!(sim.state().climate().power_emissions, 6560);
}

#[test]
fn dispatch_scores_only_actual_consumption_once_across_all_fuels() {
    scenario(&[PlayerKind::Major; 2], |w| {
        for (owner, x, award) in [(A, 2, 3), (B, 16, 2)] {
            let a = found(w, owner, x);
            let b = found(w, owner, x + 5);
            station(w, a, x + 1, BuildingKind::CoalPowerPlant);
            station(w, b, x + 4, BuildingKind::OilPowerPlant);
            let score = |w: &WorldMut<'_>| w.state().players().get(owner).unwrap().ages.era_score;
            let before = score(w);
            economy::power::settle(w, owner);
            assert_eq!(score(w), before);
            for fuel in [ResourceKind::Coal, ResourceKind::Oil] {
                w.player_mut(owner).unwrap().strategic_stock_mut()[fuel.index()] = 1;
                economy::power::settle(w, owner);
                assert_eq!(
                    w.state().players().get(owner).unwrap().power_fuel,
                    [(fuel, 1)]
                );
                assert_eq!(score(w), before + award);
            }
        }
    });
}

#[path = "dispatch/operations.rs"]
mod operations;

#[test]
fn first_power_reports_follow_station_priority_and_surplus_before_city_order() {
    use c6_sim::state::intelligence::{Contact, Gossip, Source};
    let (sim, capital) = setup(|w, capital| {
        let second = found(w, A, 8);
        station(w, capital, 3, BuildingKind::CoalPowerPlant);
        station(w, second, 7, BuildingKind::OilPowerPlant);
        w.set_met(B, A);
        w.edit_intelligence(|intel| {
            intel.record(
                B,
                A,
                Contact {
                    since: 1,
                    level: 2,
                    source: Some(Source::Mission),
                    citizen: None,
                },
            )
        });
        let mut p = w.player_mut(A).unwrap();
        p.strategic_stock_mut()[ResourceKind::Coal.index()] = 1;
        p.strategic_stock_mut()[ResourceKind::Oil.index()] = 2;
        economy::power::settle(w, A);
        assert_eq!(
            w.state().players().get(A).unwrap().power_fuel,
            [(ResourceKind::Oil, 1)]
        );
        economy::power::settle(w, A);
        // Each activation has two recipients but only one conversion.
        let payments = w
            .runtime_mut()
            .take_events()
            .into_iter()
            .filter_map(|d| match d {
                c6_sim::GameEvent::ResourceConsumed {
                    resource, amount, ..
                } => Some((resource, amount)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(payments, [(ResourceKind::Oil, 1); 2]);
    });
    let s = sim.state();
    let second = s.players().get(A).unwrap().cities[1];
    let recipients: Vec<_> = s
        .intelligence()
        .pending
        .iter()
        .filter_map(|item| match item.kind {
            Gossip::Power(city) => Some(city),
            _ => None,
        })
        .collect();
    assert_eq!(recipients, [second, capital]);
}
