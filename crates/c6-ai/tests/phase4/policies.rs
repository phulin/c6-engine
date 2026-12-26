//! XP2 RemoveData deletes five policy types (cascading to Policies) and two
//! ObsoletePolicies pairs. Exercise both the view and the command validator.
use super::*;
use c6_rules::{PolicyRestriction, PolicySlotKind};

#[test]
fn expansion_removals_survive_civic_unlocks_and_leave_other_cards_active() {
    let (r, _) = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        let mut p = w.player_mut(A).unwrap();
        p.government = r
            .governments
            .iter()
            .find(|g| g.key == "democracy")
            .unwrap()
            .kind;
        for key in [
            "civil_service",
            "mercenaries",
            "class_struggle",
            "ideology",
            "suffrage",
            "globalization",
            "the_enlightenment",
        ] {
            p.civics
                .insert(r.civics.iter().find(|c| c.key == key).unwrap().kind.index());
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
                    &Command::SetPolicies {
                        policies: vec![def.kind]
                    }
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
    let (r, _) = stock_rules();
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
            let mut p = w.player_mut(A).unwrap();
            p.government = r
                .governments
                .iter()
                .find(|g| g.key == government)
                .unwrap()
                .kind;
            p.civics.insert(inspiration.prereq_civic.unwrap().index());
        });
        let cmd = Command::SetPolicies {
            policies: vec![inspiration.kind],
        };
        assert_eq!(sim.validate(A, &cmd).is_ok(), allowed);
    }
}

fn slot(w: &mut WorldMut<'_>, keys: &[&str]) {
    let (r, _) = stock_rules();
    w.player_mut(A).unwrap().active_policies = keys
        .iter()
        .map(|&key| r.policies.iter().find(|p| p.key == key).unwrap().kind)
        .collect();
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
            w.player_mut(A).unwrap().gold = cost;
            city
        });
        let buy = |x| Command::PurchasePlot {
            city,
            plot: plot(x),
        };
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .plot_purchase_cost(city, plot(4)),
            Some(cost)
        );
        assert!(sim.validate(A, &buy(5)).is_err());
        assert!(sim.validate(A, &buy(3)).is_err());
        assert!(
            sim.validate(
                A,
                &Command::PurchasePlot {
                    city,
                    plot: PlotId::NONE
                }
            )
            .is_err()
        );
        sim.execute(A, buy(4)).unwrap();
        assert_eq!(sim.state().board().city_owner(plot(4)), Some(city));
        assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
        assert_eq!(
            economy::plot_purchase_cost(stock_rules().0, sim.state(), A, city, plot(5)),
            Some(cost * 3 / 2)
        );
        assert!(sim.validate(A, &buy(5)).is_err());
    }
}

#[test]
fn great_person_cards_count_once_per_empire_and_per_operational_building() {
    use c6_rules::GreatPersonClass as G;
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 10);
        found(w, B, 18);
        w.add_city_building(one, ids.workshop);
        w.add_city_building(two, ids.workshop);
        w.pillage_building(two, ids.workshop);
        slot(w, &["inspiration", "invention", "military_organization"]);
        c6_sim::progression::great_people::settle_great_people(r, ids, w, A);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.gp_points[G::Scientist as usize], 200);
        assert_eq!(p.gp_points[G::Engineer as usize], 700);
        let general = spawn(w, A, ids.great_general, 3);
        assert_eq!(
            c6_sim::movement::max_movement(r, w.state(), general),
            MovementPoints::from_whole(u32::from(r.unit(ids.great_general).base_movement) + 2)
        );
    });
}

#[test]
fn military_upgrade_discounts_are_independent() {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let unit = spawn(w, A, ids.warrior, 3);
        {
            let mut p = w.player_mut(A).unwrap();
            p.gold = 11000;
            p.techs
                .insert(r.unit(ids.swordsman).prereq_tech.unwrap().index());
            p.strategic_stock[ids.iron.index()] = 20;
        }
        for (key, gold, iron) in [
            ("professional_army", 5500, 20),
            ("retinues", 11000, 10),
            ("force_modernization", 5500, 10),
        ] {
            slot(w, &[key]);
            let quote = economy::actions::prepare_upgrade(r, w.state(), A, unit).unwrap();
            assert_eq!(quote.gold_cost_hundredths, gold);
            assert_eq!(quote.resource, Some((ids.iron, iron)));
        }
    });
}

#[test]
fn bastions_only_adds_defense_with_walls() {
    use c6_sim::combat::{evaluate_city_defense, evaluate_city_ranged_strength};
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let c = found(w, A, 2);
        found(w, B, 18);
        let rt = SimRuntime::rebuild(w.state());
        let defense = |w: &WorldMut<'_>| evaluate_city_defense(r, w.state(), &rt, c);
        let unfortified = defense(w);
        slot(w, &["bastions"]);
        assert_eq!(defense(w), unfortified);
        slot(w, &[]);
        w.add_city_building(c, ids.ancient_walls);
        w.edit_city(c, |city| {
            city.outer_max_hp = 100;
            city.outer_hp = 100;
        });
        let fortified = defense(w);
        let ranged = evaluate_city_ranged_strength(w.state(), c);
        slot(w, &["bastions"]);
        assert_eq!(defense(w), fortified + 6);
        assert_eq!(evaluate_city_ranged_strength(w.state(), c), ranged + 5);
    });
}

#[test]
fn cyber_warfare_only_freezes_grievances_caused_by_card_holder() {
    let (r, _) = stock_rules();
    scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        found(w, B, 10);
        found(w, C, 18);
        slot(w, &["cyber_warfare"]);
        w.add_grievances(A, B, 25);
        w.add_grievances(C, A, 25);
        w.add_grievances(B, C, 25);
        w.set_war(B, C, true);
        c6_sim::diplomacy::decay_grievances(r, w);
        let d = w.state().diplomacy();
        assert_eq!(d.get(A, B).grievances, 25);
        assert_eq!(d.get(C, A).grievances, 15);
        assert_eq!(d.get(B, C).grievances, 25);
    });
}

#[test]
fn native_conquest_uses_defeated_strength_and_strictly_earlier_era() {
    let (_, ids) = stock_rules();
    for (enemy, bonus) in [(ids.warrior, 1000), (ids.swordsman, 0)] {
        let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            slot(w, &["native_conquest"]);
            let target = spawn(w, B, enemy, 6);
            w.edit_unit(target, |u| u.hp = 1);
            spawn(w, A, ids.swordsman, 5)
        });
        let gold = sim.state().players().get(A).unwrap().gold;
        attack(&mut sim, attacker, 6);
        assert_eq!(sim.state().players().get(A).unwrap().gold, gold + bonus);
    }
}
