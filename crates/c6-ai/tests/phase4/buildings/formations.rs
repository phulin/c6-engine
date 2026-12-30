use super::*;
use c6_core::{DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{
    Leader,
    MilitaryFormation::{self, Army, Corps, Single},
};
use c6_sim::state::ProductionItem::Formation;

fn civic(w: &mut WorldMut<'_>, key: &str) {
    let k = stock_rules()
        .civics
        .iter()
        .find(|c| c.key == key)
        .unwrap()
        .kind;
    w.edit_player_facts(A, |facts| facts.civics.insert(k.index()));
}
fn military_city(w: &mut WorldMut<'_>, leader: Option<Leader>) -> CityId {
    let r = stock_rules();
    w.edit_player_facts(A, |facts| facts.leader = leader);
    let city = found(w, A, 3);
    found(w, B, 18);
    let site = r.leader(leader).map_or(DistrictKind::Encampment, |l| {
        l.district(DistrictKind::Encampment)
    });
    complete(
        w,
        city,
        District {
            kind: site,
            plot: plot(4),
        },
    );
    city
}
fn deployed(s: &GameState, kind: UnitKind, rank: MilitaryFormation) -> PlotId {
    let (_, u) = s
        .units()
        .iter()
        .find(|(_, u)| u.kind == kind && u.formation == rank)
        .unwrap();
    u.plot
}
fn produce(city: CityId, item: ProductionItem) -> Command {
    Command::City(CityOrder::Produce {
        append: false,
        city,
        item,
    })
}

#[test]
fn academy_formation_orders_require_both_the_civic_and_an_operating_discount() {
    for (tech, damaged) in [(false, false), (true, true), (true, false)] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = military_city(w, None);
            let academy = building("military_academy");
            w.add_city_building(city, academy);
            if tech {
                civic(w, "nationalism");
            }
            if damaged {
                w.pillage_building(city, academy);
            }
            city
        });
        eligible(
            &sim,
            city,
            Formation {
                kind: UnitKind::Warrior,
                rank: Corps,
            },
            tech && !damaged,
        );
        for (kind, rank) in [
            (UnitKind::Warrior, Army),
            (UnitKind::Warrior, Single),
            (UnitKind::Builder, Corps),
            (UnitKind::Galley, Corps),
        ] {
            eligible(&sim, city, Formation { kind, rank }, false);
        }
    }
}

#[test]
fn gold_buys_a_corps_after_truncating_discount_and_prefers_a_free_encampment() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = military_city(w, None);
        w.edit_player(A, |player| player.set_gold(100_000));
        w.add_city_building(city, building("military_academy"));
        civic(w, "nationalism");
        city
    });
    let item = Formation {
        kind: UnitKind::Slinger,
        rank: Corps,
    };
    // 70 - floor(70 / 4) gives 53, or 212 gold rounded down to 210.
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
            city,
            item,
            c6_sim::economy::Currency::Gold
        ),
        Some(21000)
    );
    let purchase = Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        city,
        item,
    });
    sim.execute(A, purchase.clone()).unwrap();
    assert_eq!(deployed(sim.state(), UnitKind::Slinger, Corps), plot(4));
    let corps = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Slinger)
        .unwrap()
        .1;
    assert!(corps.movement.is_zero() && !corps.movement_start.is_zero());
    assert!(corps.has_moved && !corps.acted_this_turn);
    sim.execute(A, purchase.clone()).unwrap();
    assert!(sim.execute(A, purchase).is_err());
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
            city,
            item,
            c6_sim::economy::Currency::Gold
        ),
        None
    );
    assert_eq!(sim.state().players().get(A).unwrap().gold, 58000);
    let s = sim.state();
    for p in [plot(3), plot(4)] {
        let (id, _) = s
            .units()
            .iter()
            .find(|(_, u)| u.plot == p && u.kind == UnitKind::Slinger && u.formation == Corps)
            .unwrap();
        assert_eq!(s.unit_grants(id).training.xp_bonus(), 25);
    }
}

#[test]
fn shaka_unlocks_land_formations_early_and_ikanda_stacks_with_academy() {
    let r = stock_rules();
    for academy in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = military_city(w, Some(Leader::Shaka));
            if academy {
                w.add_city_building(city, building("military_academy"));
            }
            civic(w, "mercenaries");
            let can = |w: &WorldMut<'_>, rank| {
                economy::can_produce(
                    r,
                    w.state(),
                    city,
                    Formation {
                        kind: UnitKind::Warrior,
                        rank,
                    },
                )
                .is_ok()
            };
            assert!(can(w, Corps));
            assert!(!can(w, Army));
            civic(w, "nationalism");
            city
        });
        let item = Formation {
            kind: UnitKind::Warrior,
            rank: Army,
        };
        eligible(&sim, city, item, true);
        let s = sim.state();
        assert_eq!(
            economy::city_production_cost_hundredths(r, s, s.cities().get(city).unwrap(), item),
            if academy { 6000 } else { 9000 }
        );
    }
}

#[test]
fn seaport_deploys_spanish_armadas_at_mercantilism_without_unlocking_land_corps() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = military_city(w, Some(Leader::Philip));
        w.set_terrain(plot(2), Terrain::Coast, false);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::Harbor,
                plot: plot(2),
            },
        );
        w.add_city_building(city, building("seaport"));
        w.add_city_building(city, building("military_academy"));
        civic(w, "mercantilism");
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Sailing.index()));
        w.edit_player(A, |player| player.set_gold(100000));
        city
    });
    let item = Formation {
        kind: UnitKind::Galley,
        rank: Army,
    };
    eligible(&sim, city, item, true);
    eligible(
        &sim,
        city,
        Formation {
            kind: UnitKind::Galley,
            rank: Corps,
        },
        true,
    );
    eligible(
        &sim,
        city,
        Formation {
            kind: UnitKind::Warrior,
            rank: Corps,
        },
        false,
    );
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item,
        }),
    )
    .unwrap();
    assert_eq!(deployed(sim.state(), UnitKind::Galley, Army), plot(2));
}

#[test]
fn grand_masters_chapel_in_another_city_enables_land_formation_faith_purchases() {
    for damaged in [true, false] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = military_city(w, None);
            let other = found(w, A, 11);
            let chapel = building("gov_faith");
            w.add_city_building(other, chapel);
            if damaged {
                w.pillage_building(other, chapel);
            }
            w.add_city_building(city, building("military_academy"));
            civic(w, "mobilization");
            w.edit_player(A, |player| player.set_faith(20000));
            city
        });
        let cmd = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Formation {
                kind: UnitKind::Warrior,
                rank: Army,
            },
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Formation {
                    kind: UnitKind::Warrior,
                    rank: Army
                },
                c6_sim::economy::Currency::Faith
            ),
            (!damaged).then_some(18000)
        );
        assert_eq!(sim.execute(A, cmd).is_ok(), !damaged);
        if !damaged {
            assert_eq!(sim.state().players().get(A).unwrap().faith, 2000);
            assert_eq!(deployed(sim.state(), UnitKind::Warrior, Army), plot(4));
            let army = sim
                .state()
                .units()
                .iter()
                .find(|(_, u)| u.formation == Army)
                .unwrap()
                .1;
            assert!(army.has_moved && army.movement.is_zero() && !army.acted_this_turn);
        }
    }
}

#[test]
fn training_reserves_charges_and_shares_progress_by_unit_type_across_ranks() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = military_city(w, None);
        w.add_city_building(city, building("military_academy"));
        civic(w, "nationalism");
        civic(w, "mobilization");
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::IronWorking.index()));
        w.edit_player(A, |player| {
            player.strategic_stock[ResourceKind::Iron.index()] = 45
        });
        city
    });
    let army = Formation {
        kind: UnitKind::Swordsman,
        rank: Army,
    };
    sim.execute(A, produce(city, army)).unwrap();
    let mut state = sim.snapshot();
    let player = state.players().get(A).unwrap();
    assert_eq!(player.strategic_amount(ResourceKind::Iron), 45);
    assert_eq!(economy::stockpile::available(player, ResourceKind::Iron), 0);
    assert_eq!(
        state
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap()
            .cost,
        20300
    );
    assert_eq!(
        economy::credit_production(
            &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
            city,
            100
        ),
        None
    );
    assert_eq!(
        state
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        0
    );
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap(),
    );
    let corps = Formation {
        kind: UnitKind::Swordsman,
        rank: Corps,
    };
    sim.execute(A, produce(city, corps)).unwrap();
    let order = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!((order.cost, order.progress), (13500, 100));
    let mut state = sim.snapshot();
    assert_eq!(
        economy::credit_production(
            &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
            city,
            13400
        ),
        Some(corps)
    );
    assert_eq!(
        state
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        0
    );
    assert_eq!(deployed(&state, UnitKind::Swordsman, Corps), plot(4));
}

#[test]
fn predecessor_uses_the_same_rank_and_discount_as_the_successor_order() {
    let r = stock_rules();
    for iron in [44, 45] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = military_city(w, None);
            w.add_city_building(city, building("military_academy"));
            civic(w, "nationalism");
            civic(w, "mobilization");
            w.edit_player_facts(A, |player| {
                player.techs.insert(TechKind::IronWorking.index());
            });
            w.edit_player(A, |player| {
                player.strategic_stock[ResourceKind::Iron.index()] = iron;
            });
            city
        });
        for kind in [UnitKind::Warrior, UnitKind::Swordsman] {
            let army = Formation { kind, rank: Army };
            assert_eq!(
                economy::can_produce(r, sim.state(), city, army).is_ok(),
                (iron == 45) == (kind == UnitKind::Swordsman)
            );
        }
    }
}
