//! XP2 RemoveData deletes five policy types (cascading to Policies) and two
//! ObsoletePolicies pairs. Exercise both the view and the command validator.
use super::*;
use c6_core::{BeliefId, BuildingKind, DistrictKind, ResourceKind, UnitKind};
use c6_rules::{PolicyRestriction, PolicySlotKind};
use c6_sim::{CityOrder, CultureOrder, ProgressionOrder, ReligionOrder, UnitOrder};

#[path = "policies/attachments.rs"]
mod attachments;
#[path = "policies/government.rs"]
mod government;
#[path = "policies/government_effects.rs"]
mod government_effects;
#[path = "policies/training.rs"]
mod training;
#[test]
fn expansion_removals_survive_civic_unlocks_and_leave_other_cards_active() {
    let r = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_government(
            A,
            r.governments
                .iter()
                .find(|g| g.key == "democracy")
                .unwrap()
                .kind,
        );
        for key in [
            "civil_service",
            "mercenaries",
            "class_struggle",
            "ideology",
            "suffrage",
            "globalization",
            "the_enlightenment",
        ] {
            w.grant_civic(A, r.civics.iter().find(|c| c.key == key).unwrap().kind);
        }
    });
    let available = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .available_policies();
    let deleted = [
        "meritocracy",
        "sack",
        "arsenal_of_democracy",
        "police_state",
        "patriotic_war",
    ];
    for def in &r.policies {
        let removed = deleted.contains(&def.key.as_str());
        assert_eq!(
            def.restriction == PolicyRestriction::Removed,
            removed,
            "{}",
            def.key
        );
        if removed || matches!(def.key.as_str(), "finest_hour" | "liberalism") {
            assert_eq!(available.contains(&def.kind), !removed, "{}", def.key);
            assert_eq!(
                sim.validate(
                    A,
                    &Command::Progression(ProgressionOrder::SetPolicies {
                        policies: vec![def.kind]
                    })
                )
                .is_ok(),
                !removed,
                "{}",
                def.key
            );
        }
    }
}

#[test]
fn great_person_cards_consume_wildcards_in_stock_governments() {
    let r = stock_rules();
    assert_eq!(
        r.policies
            .iter()
            .filter(|p| p.slot == PolicySlotKind::GreatPerson)
            .count(),
        12
    );
    let inspiration = r.policies.iter().find(|p| p.key == "inspiration").unwrap();
    assert_eq!(inspiration.slot, PolicySlotKind::GreatPerson);
    for (government, allowed) in [("chiefdom", false), ("oligarchy", true)] {
        let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            c6_sim::progression::great_people::initialize(w);
            w.set_government(
                A,
                r.governments
                    .iter()
                    .find(|g| g.key == government)
                    .unwrap()
                    .kind,
            );
            w.grant_civic(A, inspiration.prereq_civic.unwrap());
        });
        let cmd = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![inspiration.kind],
        });
        assert_eq!(sim.validate(A, &cmd).is_ok(), allowed);
    }
}

fn slot(w: &mut WorldMut<'_>, keys: &[&str]) {
    let r = stock_rules();
    w.set_active_policies(
        A,
        keys.iter()
            .map(|&key| r.policies.iter().find(|p| p.key == key).unwrap().kind)
            .collect(),
    );
}

#[test]
fn plot_purchase_checks_borders_price_funds_and_ownership() {
    for (keys, cost) in [
        (&[][..], 5000),
        (&["land_surveyors"][..], 4000),
        (&["expropriation"][..], 4000),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            slot(w, keys);
            w.set_gold(A, cost);
            city
        });
        let buy = |x| {
            Command::City(CityOrder::PurchasePlot {
                city,
                plot: plot(x),
            })
        };
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .is_visible(plot(4))
                .then(|| c6_sim::economy::plot_purchase_cost(sim.state(), A, city, plot(4)))
                .flatten(),
            Some(cost)
        );
        assert!(sim.validate(A, &buy(5)).is_err());
        assert!(sim.validate(A, &buy(3)).is_err());
        assert!(
            sim.validate(
                A,
                &Command::City(CityOrder::PurchasePlot {
                    city,
                    plot: PlotId::NONE
                })
            )
            .is_err()
        );
        sim.execute(A, buy(4)).unwrap();
        assert_eq!(sim.state().board().city_owner(plot(4)), Some(city));
        assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
        assert_eq!(
            economy::plot_purchase_cost(sim.state(), A, city, plot(5)),
            Some(cost * 3 / 2)
        );
        assert!(sim.validate(A, &buy(5)).is_err());
    }
}

#[test]
fn great_person_cards_count_once_per_empire_and_per_operational_building() {
    use c6_rules::GreatPersonClass as G;
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 10);
        found(w, B, 18);
        w.add_city_building(one, BuildingKind::Workshop);
        w.add_city_building(two, BuildingKind::Workshop);
        w.pillage_building(two, BuildingKind::Workshop);
        slot(w, &["inspiration", "invention", "military_organization"]);
        c6_sim::progression::great_people::settle_great_people(w, A);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.gp_points[G::Scientist as usize], 200);
        assert_eq!(p.gp_points[G::Engineer as usize], 700);
        let general = spawn(w, A, UnitKind::GreatGeneral, 3);
        assert_eq!(
            c6_sim::movement::max_movement(w.state(), general),
            MovementPoints::from_whole(u32::from(r.unit(UnitKind::GreatGeneral).base_movement) + 2)
        );
    });
}

#[test]
fn military_upgrade_discounts_are_independent() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let unit = spawn(w, A, UnitKind::Warrior, 3);
        {
            w.set_gold(A, 11000);
            w.grant_tech(A, r.unit(UnitKind::Swordsman).prereq_tech.unwrap());
            w.set_strategic_stock(A, ResourceKind::Iron, 20);
        }
        for (key, gold, iron) in [
            ("professional_army", 5500, 20),
            ("retinues", 11000, 10),
            ("force_modernization", 5500, 10),
        ] {
            slot(w, &[key]);
            let quote = economy::actions::prepare_upgrade(w.state(), A, unit).unwrap();
            assert_eq!(quote.gold_cost_hundredths, gold);
            assert_eq!(quote.resource, Some((ResourceKind::Iron, iron)));
        }
    });
}

#[test]
fn bastions_only_adds_defense_with_walls() {
    use c6_sim::combat::{evaluate_city_defense, evaluate_city_ranged_strength};
    scenario(&[PlayerKind::Major; 2], |w| {
        let c = found(w, A, 2);
        found(w, B, 18);
        let rt = SimRuntime::rebuild(w.state());
        let defense =
            |w: &WorldMut<'_>| evaluate_city_defense(c6_sim::World::from_parts(w.state(), &rt), c);
        let unfortified = defense(w);
        slot(w, &["bastions"]);
        assert_eq!(defense(w), unfortified);
        slot(w, &[]);
        w.add_city_building(c, BuildingKind::AncientWalls);
        w.set_city_outer_max_hp(c, 100);
        w.set_city_outer_hp(c, 100);
        let fortified = defense(w);
        let ranged = evaluate_city_ranged_strength(w.state(), c);
        slot(w, &["bastions"]);
        assert_eq!(defense(w), fortified + 6);
        assert_eq!(evaluate_city_ranged_strength(w.state(), c), ranged + 5);
    });
}

#[test]
fn cyber_warfare_only_freezes_grievances_caused_by_card_holder() {
    scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        found(w, B, 10);
        found(w, C, 18);
        slot(w, &["cyber_warfare"]);
        w.set_met(A, B);
        w.set_met(C, A);
        w.add_grievances(A, B, 25);
        w.add_grievances(C, A, 25);
        w.add_grievances(B, C, 25);
        w.set_war(B, C, true);
        c6_sim::diplomacy::decay_grievances(w);
        let d = w.state().diplomacy();
        assert_eq!(d.get(A, B).grievances, 25);
        assert_eq!(d.get(C, A).grievances, 15);
        assert_eq!(d.get(B, C).grievances, 25);
    });
}

#[test]
fn native_conquest_uses_defeated_strength_and_strictly_earlier_era() {
    for (enemy, bonus) in [(UnitKind::Warrior, 1000), (UnitKind::Swordsman, 0)] {
        let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            slot(w, &["native_conquest"]);
            let target = spawn(w, B, enemy, 6);
            w.set_unit_hp(target, 1);
            spawn(w, A, UnitKind::Swordsman, 5)
        });
        let gold = sim.state().players().get(A).unwrap().gold;
        attack(&mut sim, attacker, 6);
        assert_eq!(sim.state().players().get(A).unwrap().gold, gold + bonus);
    }
}

#[test]
fn governor_titles_apply_to_loyalty_before_establishment_and_prestige_after() {
    use c6_rules::{GovernorKind::Victor, GovernorPromotion::*};
    use c6_sim::diplomacy::loyalty::loyalty_per_turn_q8;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_governor_titles(A, 3);
        slot(w, &["civil_prestige", "communications_office"]);
        city
    });
    let promote = |promotion| Command::Progression(ProgressionOrder::PromoteGovernor { promotion });
    assert!(sim.validate(A, &promote(GarrisonCommander)).is_err());
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::AppointGovernor { governor: Victor }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: Victor,
            city,
        }),
    )
    .unwrap();
    let rt = SimRuntime::rebuild(sim.state());
    let before = loyalty_per_turn_q8(c6_sim::World::from_parts(sim.state(), &rt), city);
    assert!(sim.validate(A, &promote(Embrasure)).is_err());
    sim.execute(A, promote(GarrisonCommander)).unwrap();
    assert_eq!(
        loyalty_per_turn_q8(c6_sim::World::from_parts(sim.state(), &rt), city),
        before + 256
    );
    assert!(sim.validate(A, &promote(GarrisonCommander)).is_err());
    sim.validate(A, &promote(Embrasure)).unwrap();
    let housing = economy::city_housing(sim.state(), city);
    let amenities = economy::city_net_amenities(sim.state(), city);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    for turn in 1..=3 {
        state.world_mut(&mut context).advance_governors(A);
        let active = i32::from(turn == 3);
        assert_eq!(economy::city_housing(&state, city), housing + 2 * active);
        assert_eq!(
            economy::city_net_amenities(&state, city),
            amenities + active
        );
    }
    let restored: GameState = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(restored.players().get(A).unwrap().is_established(Victor));
}

#[test]
fn inquisition_spends_an_apostle_or_one_charge_and_unlocks_heresy_removal() {
    let r = stock_rules();
    let kind = r
        .units
        .iter()
        .find(|u| u.flags.requires_inquisition)
        .unwrap()
        .kind;
    for (card, charges, survives) in [(false, 3, false), (true, 2, true), (true, 1, false)] {
        let (mut sim, (city, apostle, rel, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let rival = found(w, B, 18);
            economy::complete_item(
                w,
                city,
                c6_sim::state::ProductionItem::District {
                    kind: DistrictKind::HolySite,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, BuildingKind::Temple);
            let prophet = spawn(w, A, UnitKind::GreatProphet, 3);
            let rel = c6_sim::progression::religion::apply_found_religion(
                w,
                A,
                prophet,
                city,
                BeliefId::Tithe,
                BeliefId::WorkEthic,
            );
            let prophet = spawn(w, B, UnitKind::GreatProphet, 18);
            let other = c6_sim::progression::religion::apply_found_religion(
                w,
                B,
                prophet,
                rival,
                BeliefId::Tithe,
                BeliefId::WorkEthic,
            );
            w.clear_city_faiths(city);
            w.add_city_religion_pressure(city, rel, 1000);
            w.add_city_religion_pressure(city, other, 400);
            if card {
                slot(w, &["inquisition"]);
            }
            w.set_faith(A, 100000);
            let apostle = spawn(w, A, UnitKind::Apostle, 3);
            w.set_unit_charges(apostle, charges);
            w.set_unit_religion(apostle, Some(rel));
            (city, apostle, rel, other)
        });
        let buy = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(kind),
        });
        assert!(sim.validate(A, &buy).is_err());
        let start = sim.state().players().get(A).unwrap().ages.era_score;
        sim.execute(
            A,
            Command::Religion(ReligionOrder::LaunchInquisition { apostle }),
        )
        .unwrap();
        assert_eq!(
            sim.state()
                .units()
                .get(apostle)
                .map(|u| (u.charges, u.movement)),
            survives.then_some((1, MovementPoints::ZERO))
        );
        assert!(sim.state().players().get(A).unwrap().launched_inquisition);
        assert_eq!(
            sim.state().players().get(A).unwrap().ages.era_score,
            start + 2
        );
        sim.execute(A, buy).unwrap();
        let inquisitor = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == kind)
            .unwrap()
            .0;
        let purge = Command::Religion(ReligionOrder::RemoveHeresy { inquisitor });
        assert!(sim.validate(A, &purge).is_err());
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .reset_unit_movement(inquisitor);
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, purge).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.pressure_q8(other), 100 * 256);
        assert_eq!(c.pressure_q8(rel), 1150 * 256);
    }
}

#[test]
fn censorship_blocks_foreign_bands_in_both_step_and_route_queries() {
    let r = stock_rules();
    let band = r
        .units
        .iter()
        .find(|u| u.promotion_class == c6_rules::UnitClass::RockBand)
        .unwrap()
        .kind;
    for block in [false, true] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            if block {
                slot(w, &["music_censorship"]);
            }
            let before = economy::city_net_amenities(w.state(), city);
            w.set_city_population(city, 10);
            assert_eq!(
                economy::city_net_amenities(w.state(), city),
                before - 4 - i32::from(block)
            );
            spawn(w, B, band, 4)
        });
        let v = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(
            v.iter_legal_step_moves(unit)
                .collect::<Vec<_>>()
                .contains(&plot(3)),
            !block
        );
        assert_eq!(
            v.spatial_queries(Default::default())
                .route(unit, plot(3))
                .is_some(),
            !block
        );
    }
}

#[test]
fn war_weariness_uses_target_land_era_and_domestic_exemption() {
    for (policy, x, expected) in [
        ("propaganda", 6, 42),
        ("defense_of_motherland", 6, 56),
        ("defense_of_motherland", 3, 0),
        ("propaganda", 3, 21),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            slot(w, &[policy]);
            w.set_war(A, B, true);
            w.set_world_era(c6_rules::Era::Medieval);
            spawn(w, B, UnitKind::Warrior, x);
            spawn(w, A, UnitKind::Warrior, x - 1)
        });
        attack(&mut sim, unit, x);
        assert_eq!(sim.state().diplomacy().get(A, B).weariness, expected);
        assert_eq!(sim.state().diplomacy().get(B, A).weariness, 0);
    }
}

#[test]
fn gandhi_adds_enemy_weariness_before_policy_discounts_are_applied() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_leader(B, Some(c6_rules::Leader::Gandhi));
        slot(w, &["propaganda"]);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 6);
        spawn(w, A, UnitKind::Warrior, 5)
    });
    attack(&mut sim, unit, 6);
    assert_eq!(sim.state().diplomacy().get(A, B).weariness, 32 * 175 / 100);
}

#[test]
fn weariness_decays_before_allocating_to_conquered_then_founded_cities() {
    use c6_sim::diplomacy::{apply_make_peace, weariness::settle};
    scenario(&[PlayerKind::Major; 3], |w| {
        let cap = found(w, A, 2);
        let other = found(w, A, 7);
        let conquered = found(w, B, 12);
        found(w, B, 17);
        found(w, C, 22);
        w.transfer_city(conquered, A);
        w.set_city_population(cap, 8);
        w.set_city_population(conquered, 2);
        w.set_war(A, B, true);
        w.change_weariness(A, B, 2450);
        w.set_met(A, C);
        w.change_weariness(A, C, 599);
        settle(w, A);
        let loss = |w: &WorldMut<'_>, id| w.state().cities().get(id).unwrap().weariness_amenities;
        assert_eq!(
            (loss(w, conquered), loss(w, cap), loss(w, other)),
            (4, 2, 0)
        );
        assert_eq!(w.state().diplomacy().get(A, C).weariness, 399);
        apply_make_peace(w, A, B);
        assert_eq!(w.state().diplomacy().get(A, B).weariness, 400);
        settle(w, A);
        assert_eq!((loss(w, conquered), loss(w, cap)), (0, 0));
        assert_eq!(w.state().diplomacy().get(A, B).weariness, 200);
    });
}

#[test]
fn hallyu_expands_new_rock_band_choices_without_rerolling_existing_offers() {
    let r = stock_rules();
    let band = r
        .units
        .iter()
        .find(|u| u.promotion_class == c6_rules::UnitClass::RockBand)
        .unwrap()
        .kind;
    let (mut sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 9);
        found(w, B, 18);
        for city in [one, two] {
            economy::complete_item(w, city, c6_sim::state::ProductionItem::Unit(band));
            slot(w, &["future_victory_culture"]);
        }
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let units = v
        .owned_units()
        .filter(|(_, u)| u.kind == band)
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    let limited = v.iter_legal_promotions(units[0]).collect::<Vec<_>>();
    let all = v.iter_legal_promotions(units[1]).collect::<Vec<_>>();
    assert_eq!(limited.len(), 3);
    assert_eq!(all.len(), 12);
    let promote = |promotion| {
        Command::Unit(UnitOrder::PromoteUnit {
            unit: units[0],
            promotion,
        })
    };
    assert!(
        sim.validate(
            A,
            &promote(*all.iter().find(|p| !limited.contains(p)).unwrap())
        )
        .is_err()
    );
    sim.execute(A, promote(limited[0])).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().promotion_history,
        vec![(limited[0], 1)]
    );
}

#[test]
fn every_available_card_has_a_compiled_effect() {
    let r = stock_rules();
    for def in &r.policies {
        if def.restriction != PolicyRestriction::Removed {
            assert!(!def.modifiers.is_empty(), "{}", def.key);
        }
    }
}

#[test]
fn flower_power_exempts_bands_and_rewards_peaceful_hosts() {
    let r = stock_rules();
    let band = r
        .units
        .iter()
        .find(|u| u.promotion_class == c6_rules::UnitClass::RockBand)
        .unwrap();
    for war in [false, true] {
        let (mut sim, (home, unit)) = scenario(&[PlayerKind::Major; 3], |w| {
            let home = found(w, A, 2);
            let venue = found(w, B, 10);
            found(w, C, 18);
            slot(w, &["flower_power"]);
            // Concert results are archived once a player has an intelligence contact.
            w.record_contact_knowledge(
                B,
                A,
                c6_sim::state::intelligence::Contact {
                    since: 1,
                    level: 0,
                    source: None,
                    citizen: None,
                },
            );
            w.set_met(A, B);
            if war {
                w.set_war(B, C, true);
            }
            w.grant_civic(A, band.prereq_civic.unwrap());
            economy::complete_item(
                w,
                venue,
                c6_sim::state::ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(9),
                },
            );
            economy::complete_item(
                w,
                venue,
                c6_sim::state::ProductionItem::Building(BuildingKind::University),
            );
            assert_eq!(
                w.state()
                    .cities()
                    .get(venue)
                    .unwrap()
                    .building_plot(BuildingKind::University),
                Some(plot(9))
            );
            (home, spawn(w, A, band.kind, 9))
        });
        assert_eq!(
            economy::gold_purchase_cost_hundredths(
                sim.state(),
                home,
                c6_sim::state::ProductionItem::Unit(UnitKind::Warrior)
            ),
            Some(32000)
        );
        assert_eq!(
            economy::faith_purchase_cost_hundredths(sim.state(), home, band.kind),
            Ok(60000)
        );
        let play = Command::Culture(CultureOrder::PerformConcert { unit });
        assert!(sim.validate(A, &play).is_err());
        let plot = sim.state().units().get(unit).unwrap().plot;
        let status = c6_sim::progression::concerts::status_at(sim.state(), A, unit, plot).unwrap();
        assert_eq!(
            status.unmet,
            Some(c6_sim::progression::concerts::ConcertRequirement::Name)
        );
        assert_eq!((status.base_tourism, status.retirement_percent), (500, 50));
        sim.execute(
            A,
            Command::Culture(CultureOrder::NameBand {
                unit,
                name: "The Dial Queues".into(),
            }),
        )
        .unwrap();
        let quote = c6_sim::progression::concerts::prepare(sim.state(), A, unit).unwrap();
        assert_eq!(quote.base_tourism, 500);
        assert_eq!(quote.weights, [4, 16, 36, 52, 52, 36]);
        let save = serde_json::to_vec(sim.state()).unwrap();
        let mut restored = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap());
        let before = sim.state().players().get(A).unwrap().ages.era_score;
        let mut roll = {
            let mut rng = sim.state().rng().gameplay;
            rng.below(quote.weights.iter().sum())
        };
        let stars = 6 - quote
            .weights
            .iter()
            .position(|&weight| {
                if roll < weight {
                    return true;
                }
                roll -= weight;
                false
            })
            .unwrap();
        sim.execute(A, play.clone()).unwrap();
        assert_eq!(
            sim.state().players().get(A).unwrap().ages.era_score,
            before + 3
        );
        restored.execute(A, play.clone()).unwrap();
        assert_eq!(sim.state(), restored.state());
        let retired = c6_rules::ConcertResult::STOCK[6 - stars as usize].retires;
        let base = [0, 375, 1000, 375, 1250, 500, 1500][stars as usize];
        assert_eq!(
            sim.state().players().get(A).unwrap().cumulative_tourism[B.index()],
            if war { base } else { base * 3 / 2 }
        );
        assert_eq!(sim.state().units().get(unit).is_none(), retired);
        assert!(sim.validate(A, &play).is_err());
    }
}

#[test]
fn dark_age_cards_follow_inclusive_world_era_windows() {
    use c6_rules::{Age, Era::*};
    let r = stock_rules();
    let windows = [
        ("monasticism", Classical, Medieval),
        ("twilight_valor", Classical, Renaissance),
        ("inquisition", Classical, Renaissance),
        ("isolationism", Classical, Industrial),
        ("letters_of_marque", Renaissance, Modern),
        ("robber_barons", Industrial, Atomic),
        ("elite_forces", Industrial, Future),
        ("collectivism", Modern, Atomic),
        ("rogue_state", Atomic, Future),
        ("flower_power", Atomic, Future),
        ("cyber_warfare", Information, Future),
        ("automated_workforce", Information, Future),
        ("disinformation_campaign", Information, Future),
    ];
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
    });
    for era in [
        Ancient,
        Classical,
        Medieval,
        Renaissance,
        Industrial,
        Modern,
        Atomic,
        Information,
        Future,
    ] {
        for age in [Age::Normal, Age::Dark, Age::Golden, Age::Heroic] {
            let mut s = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.set_world_era(era);
            w.set_age(A, age);
            let sim = Simulator::from_snapshot(s);
            let available = PlayerView::from_simulator(&sim, A)
                .unwrap()
                .available_policies();
            for (key, first, last) in windows {
                let card = r.policies.iter().find(|d| d.key == key).unwrap();
                assert_eq!(
                    available.contains(&card.kind),
                    age == Age::Dark && (first..=last).contains(&era),
                    "{key} {age:?} {era:?}"
                );
            }
        }
    }
}

#[test]
fn limes_counts_both_tsikhe_bindings_and_finest_hour_tests_the_battle_and_unit_separately() {
    use c6_rules::{Channel, Leader, TargetKind};
    use c6_sim::{modifiers::Evaluation, state::ProductionItem};
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::Tamar));
        let city = found(w, A, 4);
        let walls = |w: &WorldMut<'_>| {
            let mut ctx = Evaluation::for_city(w.state(), A, city);
            ctx.production = Some(ProductionItem::Building(BuildingKind::Tsikhe));
            ctx.sum_i32(TargetKind::City, Channel::BuildingProductionPercent)
        };
        let base = walls(w);
        slot(w, &["limes"]);
        assert_eq!(walls(w), base + 200);
        slot(w, &[]);
        let unit = spawn(w, A, UnitKind::Warrior, 5);
        let attack = |w: &WorldMut<'_>, target| {
            c6_sim::combat::evaluate_unit_strength(
                w.as_world(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(5),
                plot(target),
            )
        };
        let base = attack(w, 6);
        slot(w, &["finest_hour"]);
        assert_eq!(attack(w, 6), base);
        assert_eq!(attack(w, 4), base + 5);
    });
}
