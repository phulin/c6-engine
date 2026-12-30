//! Price alternative orders using dated discoveries. The moment records
//! identify the unit types but carry neither a purchase nor an origin.
use super::*;
use crate::state::MomentKey;
use c6_core::{ResourceKind, UnitKind};
use c6_rules::MilitaryFormation::{Army, Corps};

#[test]
#[ignore = "requires GOTM 222 pair, ratings with construction counts and historic moments"]
fn gotm_222_formation_payments() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let moments = read("C6_GOTM_222_MOMENTS");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let leader = r.leader(Some(Leader::Shaka)).unwrap();
    let counts = &data["military_counts"];
    let impi = leader.unit(r.unit(UnitKind::Spearman).upgrade_to.unwrap());
    for (kind, count, total) in [
        (UnitKind::Scout, 7, 7),
        (UnitKind::Spearman, 1, 1),
        (impi, 0, 1),
        (UnitKind::HeavyChariot, 3, 3),
    ] {
        let def = r.unit(kind);
        assert_eq!(counts[&def.key]["index"], def.collection_index);
        assert_eq!(counts[&def.key]["constructed"], count);
        assert_eq!(
            pair["totals"]["UnitsTrainedByType"][format!("UNIT_{}", def.key.to_uppercase())],
            total
        );
    }
    for (turn, key, kind) in [
        (116, "FORMATION_CORPS_FIRST_IN_WORLD", UnitKind::Scout),
        (121, "UNIT_CREATED_FIRST_UNIQUE", impi),
        (169, "FORMATION_ARMY_FIRST_IN_WORLD", UnitKind::HeavyChariot),
    ] {
        let name = format!("MOMENT_{key}");
        let row = moments
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["turn"] == turn && m["kind"] == name && m["seat"] == 0)
            .unwrap();
        assert_eq!(row["extra"][0][1], counts[&r.unit(kind).key]["index"]);
        let mut s = opening(&pair, Leader::Shaka);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        crate::traits::initialize(&mut w, actor, leader);
        let center = PlotId::new(1578);
        let city =
            crate::lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, center, String::new());
        let plot = PlotId::new(1654);
        w.claim_plot_for_city(city, plot);
        w.set_turn(102);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: leader.district(c6_core::DistrictKind::Encampment),
                plot,
            },
        );
        w.set_turn(turn);
        let stats = &pair["turns"][turn as usize - 1]["stats"];
        let p = w.player_mut(actor).unwrap();
        let research = &data["actions"]["discoveries"];
        for event in research["TechsAcquired"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| num(&e[0]) < turn)
        {
            p.techs.insert(
                r.techs
                    .iter()
                    .find(|d| event[1] == d.collection_index)
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        for event in research["CivicsAcquired"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| num(&e[0]) < turn)
        {
            p.civics.insert(
                r.civics
                    .iter()
                    .find(|d| event[1] == d.collection_index)
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        let balance = i64::from(num(&stats["Gold"])) * 100;
        p.set_gold(balance);
        if kind == impi {
            // Ordinary upgrade without Professional Army. Even with a
            // funded purchase the player's creation counter would differ.
            let spear = crate::world::spawn_unit(&mut w, actor, UnitKind::Spearman, center, None);
            let plan = economy::actions::prepare_upgrade(r, w.state(), actor, spear).unwrap();
            assert_eq!(plan.next_kind, impi);
            assert_eq!(plan.gold_cost_hundredths, 13000);
            let unit = economy::actions::apply_upgrade(&mut w, actor, plan);
            let p = w.state().players().get(actor).unwrap();
            assert_eq!(p.unit_built_count(impi), 0);
            assert_eq!(p.gold, balance - 13000);
            assert!(
                w.state()
                    .history()
                    .contains(&(actor, MomentKey::UniqueUnit(impi)))
            );
            let u = w.state().units().get(unit).unwrap();
            assert!(u.has_moved && u.movement.is_zero() && u.acted_this_turn);
            continue;
        }
        let (rank, price) = if kind == UnitKind::Scout {
            (Corps, 18000)
        } else {
            (Army, 58500)
        };
        let item = ProductionItem::Formation { kind, rank };
        // Stirrups is known. Test both sides of the discounted Knight
        // Army's Iron threshold, without inferring actual availability.
        if rank == Army {
            w.player_mut(actor)
                .unwrap()
                .change_reserved_resource(ResourceKind::Iron, 20);
            for amount in [65, 64] {
                w.player_mut(actor).unwrap().strategic_stock[ResourceKind::Iron.index()] = amount;
                assert_eq!(
                    economy::can_produce(r, w.state(), city, item).is_ok(),
                    amount == 64
                );
            }
        }
        assert_eq!(
            economy::gold_purchase_cost_hundredths(r, w.state(), city, item),
            Some(price)
        );
        let mut sim = Simulator::from_snapshot(s);
        sim.execute(
            actor,
            Command::City(CityOrder::Purchase {
                currency: crate::economy::Currency::Gold,
                city,
                item,
            }),
        )
        .unwrap();
        let saved: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let p = saved.players().get(actor).unwrap();
        assert_eq!(p.gold, balance - price);
        assert_eq!(p.unit_built_count(kind), 1);
        let u = saved.units().get(*p.units.last().unwrap()).unwrap();
        assert_eq!((u.kind, u.formation, u.plot), (kind, rank, plot));
        assert!(u.has_moved && !u.acted_this_turn && u.movement.is_zero());
        assert!(
            saved
                .history()
                .contains(&(actor, MomentKey::Formation { naval: false, rank }))
        );
    }
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with strategic production"]
fn gotm_222_bombard_balance() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let account = &data["production"];
    let stock = &account["stock"];
    let iron = &stock["iron"];
    assert_eq!(iron["amount"], 212);
    assert_eq!(iron["reserved"], 0);
    assert_eq!(iron["extracted_q8"], 10 * 256);
    assert_eq!(iron["free"], 6);
    let r = stock_rules();
    let unit = |key| r.units.iter().find(|u| u.key == key).unwrap();
    let bombard = unit("bombard");
    let artillery = unit("artillery");
    for def in [bombard, artillery] {
        let counts = &data["military_counts"][&def.key];
        assert_eq!(counts["index"], def.collection_index);
        assert_eq!(counts["constructed"], 8);
    }
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = PlotId::new(num(&account["city"]));
    let city =
        crate::lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, center, String::new());
    // Supply a single-unit order and control the credit that moves to
    // Artillery. The save only gives the Bombard balance after replacement.
    let p = w.player_mut(actor).unwrap();
    p.techs.insert(bombard.prereq_tech.unwrap().index());
    p.strategic_stock[ResourceKind::Niter.index()] = 80;
    p.strategic_stock[ResourceKind::Oil.index()] = 1;
    let item = ProductionItem::Unit(bombard.kind);
    let order = crate::state::ProductionOrder {
        item,
        progress: 0,
        fraction: 0,
        cost: bombard.cost * 100,
    };
    economy::can_produce(r, w.state(), city, item).unwrap();
    economy::queue::place_request(&mut w, city, order, false, None);
    economy::credit_production(&mut w, city, 1200);
    w.player_mut(actor)
        .unwrap()
        .techs
        .insert(artillery.prereq_tech.unwrap().index());
    economy::credit_production(&mut w, city, 7000);
    let saved: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let c = saved.cities().get(city).unwrap();
    assert_eq!(
        (c.queue[0].item, c.queue[0].progress),
        (ProductionItem::Unit(artillery.kind), 8200)
    );
    assert_eq!(c.suspended[0].item, item);
    assert_eq!(
        c.suspended[0].progress * 256 / 100,
        account["bombard_q8"].as_i64().unwrap() as i32
    );
    assert_eq!(c.suspended[0].fraction, 0);
    assert_eq!(economy::production_turns(r, &saved, c, item, 7000), Some(5));
    let mut s = saved;
    let mut w = s.world_mut(&mut context);
    // With no remaining Oil a Bombard can be selected again. A negative
    // balance is uninvested for both the start and first-credit tests.
    assert_eq!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .strategic_amount(ResourceKind::Oil),
        0
    );
    economy::can_produce(r, w.state(), city, item).unwrap();
    economy::queue::place_request(&mut w, city, order, false, None);
    assert_eq!(
        economy::stockpile::available(w.state().players().get(actor).unwrap(), ResourceKind::Niter),
        40
    );
    for (niter, balance) in [(40, -3500), (20, 0), (0, 3500), (0, 7000)] {
        economy::credit_production(&mut w, city, 3500);
        assert_eq!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .strategic_amount(ResourceKind::Niter),
            niter
        );
        assert_eq!(
            w.state().cities().get(city).unwrap().queue[0].progress,
            balance
        );
    }
}
