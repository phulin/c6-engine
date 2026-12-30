use super::actions::{activate, setup};
use super::*;
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, UnitKind};
use c6_rules::{CityState, DistrictRole, GovernorKind, GovernorPromotion};
use c6_sim::state::ProductionOrder;

const SCI: usize = G::Scientist as usize;

fn republic(w: &mut WorldMut<'_>) -> CityId {
    let city = found(w, A, 2);
    found(w, B, 15);
    for (actor, leader) in [(A, Leader::Trajan), (B, Leader::QinShiHuang)] {
        let mut p = w.player_mut(actor).unwrap();
        p.set_leader(Some(leader));
        p.set_human_difficulty(Some(Difficulty::Prince));
        p.set_government(GovernmentKind::ClassicalRepublic);
    }
    w.add_city_building(city, BuildingKind::Library);
    city
}

#[test]
fn classical_republic_carry_survives_restore_prices_and_both_payment_methods() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        republic(w);
        w.change_person_points(A, G::Scientist, 3700);
        w.player_mut(A).unwrap().set_gold(21500);
        for _ in 0..20 {
            settle_great_people(w, A);
        }
    });
    // Twenty increments of 294/256 stop just short of 23 points.
    let mut sim = restore(&sim, A);
    let offer = choice(&sim, A, G::Scientist).unwrap();
    assert!(!offer.can_recruit && !offer.claimed_by_you);
    assert_eq!((offer.gold_cost, offer.faith_cost), (Some(215), Some(160)));
    let mut state = sim.snapshot();
    perform(&mut sim, A, Patronize(offer.person, Gold));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(
        (p.gold, p.gp_points[SCI], p.gp_fractions.balance[SCI]),
        (0, 96, 56)
    );
    assert!(
        sim.state()
            .units()
            .get(p.units[0])
            .unwrap()
            .movement
            .is_zero()
    );
    settle_great_people(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        A,
    );
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert!(choice(&sim, A, G::Scientist).unwrap().claimed_by_you);
    perform(&mut sim, A, Recruit(offer.person));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!((p.gp_points[SCI], p.gp_fractions.balance[SCI]), (111, 46));
}

#[test]
fn sub_cent_lead_breaks_tie_and_survives_the_pass_to_rome() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        republic(w);
        let other = w.state().players().get(B).unwrap().capital;
        w.add_city_building(other, BuildingKind::Library);
        // After China's +294 ticks both show 60.14, with China ahead by one tick.
        w.change_person_points_precise(A, G::Scientist, 6000 * 64 + 37 * 25);
        w.change_person_points(B, G::Scientist, 5900);
        settle_great_people(w, B);
    });
    let mut sim = restore(&sim, B);
    let offer = choice(&sim, B, G::Scientist).unwrap();
    assert_eq!(offer.pass_cost, Some(12));
    perform(&mut sim, B, Pass(offer.person));
    let offer = choice(&sim, A, G::Scientist).unwrap();
    assert!(offer.claimed_by_you);
    assert_eq!(offer.points_cost, 48);
    let p = sim.state().players().get(B).unwrap();
    assert_eq!((p.gp_points[SCI], p.gp_fractions.balance[SCI]), (4814, 54));
}

#[test]
fn bologna_and_policy_points_follow_city_rates_and_projects_bypass_both() {
    let r = stock_rules();
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let city = republic(w);
            w.set_met(A, C);
            w.player_mut(C)
                .unwrap()
                .set_city_state(Some(CityState::Bologna));
            w.add_envoys(A, C, 3);
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(3),
                },
            );
            super::super::governors::establish(
                w,
                city,
                GovernorKind::Pingala,
                &[GovernorPromotion::Grants],
                GovernorKind::Pingala.turns_to_establish(),
            );
            settle_great_people(w, A);
            // Pingala doubles the Campus and Library, then Bologna grants one
            // empire point. Classical Republic applies to all five.
            assert_eq!(w.state().players().get(A).unwrap().gp_earned[SCI], 574);
            let project = r
                .projects
                .iter()
                .find(|d| d.key == "campus_research_grants")
                .unwrap()
                .kind;
            economy::complete_item(w, city, ProductionItem::Project(project));
            assert_eq!(w.state().players().get(A).unwrap().gp_earned[SCI], 1574);
            let mut p = w.player_mut(A).unwrap();
            p.set_government(GovernmentKind::Chiefdom);
            *p.active_policies_mut() = ["collectivism", "inspiration"]
                .map(|key| r.policies.iter().find(|d| d.key == key).unwrap().kind)
                .to_vec();
            settle_great_people(w, A);
            // +100 and -50 are additive in the city, then +1 and +2 externally.
            assert_eq!(w.state().players().get(A).unwrap().gp_earned[SCI], 600);
            w.pillage_building(city, BuildingKind::Library);
            settle_great_people(w, A);
            assert_eq!(w.state().players().get(A).unwrap().gp_earned[SCI], 350);
        },
    );
}

#[test]
fn unused_class_converts_last_turn_earnings_including_fraction_and_project() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = republic(w);
        settle_great_people(w, A);
        w.edit_great_people(|gp| gp.current[SCI] = None);
        let project = r
            .projects
            .iter()
            .find(|d| d.key == "campus_research_grants")
            .unwrap()
            .kind;
        economy::complete_item(w, city, ProductionItem::Project(project));
        let mut ticks = 0;
        for _ in 0..20 {
            ticks +=
                economy::treasury::income_with_production(r, w.state(), A, |_, _, _, _| {}).faith;
            settle_great_people(w, A);
        }
        // The religion step credits the prior earnings, never the point update.
        assert_eq!(ticks, 20 * 294 + 10 * 256);
        assert_eq!(w.state().players().get(A).unwrap().faith, 0);
    });
}

#[test]
fn great_person_grants_refund_only_queued_production_and_advance_the_front() {
    for (name, role, building) in [
        ("hypatia", DistrictRole::Campus, BuildingKind::Library),
        (
            "isaac_newton",
            DistrictRole::Campus,
            BuildingKind::University,
        ),
        (
            "james_watt",
            DistrictRole::IndustrialZone,
            BuildingKind::Workshop,
        ),
        (
            "giovanni_de_medici",
            DistrictRole::CommercialHub,
            BuildingKind::Bank,
        ),
    ] {
        for queued in [false, true] {
            let (mut sim, city, u) = setup(name, Some(role), |w, c| {
                w.edit_city(c, |c| {
                    c.production_overflow = 125;
                    c.overflow_fraction = 50;
                    let order = ProductionOrder {
                        item: ProductionItem::Building(building),
                        cost: 10000,
                        progress: 200,
                        fraction: 25,
                    };
                    c.queue.clear();
                    if queued {
                        c.queue.push(order);
                    } else {
                        c.suspended.push(order);
                    }
                    c.queue.push(ProductionOrder {
                        item: ProductionItem::Unit(UnitKind::Warrior),
                        cost: 4000,
                        progress: 0,
                        fraction: 0,
                    });
                });
            });
            activate(&mut sim, u);
            let sim = restore(&sim, A);
            let c = sim.state().cities().get(city).unwrap();
            assert!(c.has_building(building), "{name}");
            assert_eq!(
                c.active_order().unwrap().item,
                ProductionItem::Unit(UnitKind::Warrior)
            );
            assert_eq!(c.suspended.is_empty(), queued);
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .building_progress(city, building),
                Some(if queued { 0 } else { 2 })
            );
            assert_eq!(
                PlayerView::from_simulator(&sim, B)
                    .unwrap()
                    .building_progress(city, building),
                None
            );
            assert_eq!(
                (c.production_overflow, c.overflow_fraction),
                if queued { (326, 11) } else { (125, 50) },
                "{name}"
            );
        }
    }
}

#[test]
fn hypatia_respects_construction_bans_but_still_improves_existing_libraries() {
    use c6_sim::state::congress::{Resolution, Target};
    let r = stock_rules();
    let (mut sim, city, u) = setup("hypatia", Some(DistrictRole::Campus), |w, _| {
        let other = found(w, A, 9);
        w.add_city_building(other, BuildingKind::Library);
        w.edit_congress(|c| {
            c.resolutions.push(Resolution {
                target: Target::District(DistrictKind::Campus),
                support: false,
            })
        });
    });
    let other = sim.state().players().get(A).unwrap().cities[1];
    // Isolate the building bonus before the second city's amenity penalty.
    let science = |state: &GameState| {
        c6_sim::modifiers::sum_yields(
            r,
            state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::YieldFlat,
            &c6_sim::modifiers::EvalContext::for_city(A, other),
        )
        .science
    };
    let before = science(sim.state());
    activate(&mut sim, u);
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(BuildingKind::Library)
    );
    assert_eq!(science(sim.state()), before + 100);
}

#[test]
fn newton_refunds_a_queued_repair_without_clearing_pillage() {
    let (mut sim, city, u) = setup("isaac_newton", Some(DistrictRole::Campus), |w, c| {
        w.add_city_building(c, BuildingKind::Library);
        w.pillage_building(c, BuildingKind::Library);
        w.edit_city(c, |c| {
            c.queue = vec![ProductionOrder {
                item: ProductionItem::RepairBuilding(BuildingKind::Library),
                progress: 200,
                fraction: 25,
                cost: 2300,
            }]
        });
    });
    activate(&mut sim, u);
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.queue.is_empty());
    // The Library's 67 whole points of pillage credit and the two
    // invested points share a single XP2 production balance.
    assert_eq!((c.production_overflow, c.overflow_fraction), (6900, 25));
    assert!(c.full_cost_repairs.contains(BuildingKind::Library.index()));
    assert!(!c.has_operating_building(BuildingKind::Library));
    assert!(c.has_building(BuildingKind::University));
}
