use super::*;
use c6_core::{BeliefId, BuildingKind, DistrictKind, ImprovementKind, PolicyKind, UnitKind};
use c6_core::{Direction, ReligionId, Yields};
use c6_rules::{GreatPersonClass, Leader, WorkKind};
use c6_sim::state::{
    ProductionItem::{self, Building, District},
    Religion,
    works::{Slot, Venue, Work},
};

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}
fn poland(w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let l = r.leader(Some(Leader::Jadwiga)).unwrap();
    w.edit_player_facts(A, |p| {
        p.leader = Some(l.leader);
    });
    w.edit_player(A, |p| {
        p.unique_units.insert(l.unit(kind("cuirassier")).index());
        p.unique_buildings
            .insert(l.building(BuildingKind::Market).index());
    });
}
fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}
fn found_faith(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> ReligionId {
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    })
}
#[test]
fn chiefdom_exchanges_one_military_slot_for_a_wildcard() {
    for enabled in [false, true] {
        let (mut sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
            if enabled {
                poland(w);
            }
            found(w, A, 3);
            found(w, B, 18);
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(c6_core::CivicKind::CodeOfLaws.index())
            });
        });
        let cmd = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![PolicyKind::UrbanPlanning, PolicyKind::GodKing],
        });
        assert_eq!(sim.validate(A, &cmd).is_ok(), enabled);
        if enabled {
            sim.execute(A, cmd).unwrap();
        }
    }
}

#[test]
fn sukiennice_replaces_market_and_pays_origin_only_for_each_route_type() {
    let r = stock_rules();
    let k = r
        .leader(Some(Leader::Jadwiga))
        .unwrap()
        .building(BuildingKind::Market);
    let b = r.building(k);
    assert_eq!(b.person_points, [(GreatPersonClass::Merchant, 1)]);
    assert_eq!(b.yields, Yields::whole(0, 0, 2, 0, 0, 0));
    let (sim, (home, domestic, abroad)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        let home = found(w, A, 3);
        let other = found(w, A, 10);
        let abroad = found(w, B, 16);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(c6_core::TechKind::Currency.index())
        });
        complete(
            w,
            home,
            District {
                kind: DistrictKind::CommercialHub,
                plot: plot(4),
            },
        );
        (home, other, abroad)
    });
    let items = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_producible_items(home)
        .collect::<Vec<_>>();
    assert!(items.contains(&Building(k)) && !items.contains(&Building(BuildingKind::Market)));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    complete(&mut w, home, Building(k));
    let before = economy::trade::trade_capacity(r, sim.state(), A);
    assert_eq!(economy::trade::trade_capacity(r, w.state(), A), before + 1);
    let diff = |from, to| {
        economy::trade::route_yields(r, w.state(), from, to)
            - economy::trade::route_yields(r, sim.state(), from, to)
    };
    assert_eq!(diff(home, domestic), Yields::whole(0, 0, 4, 0, 0, 0));
    assert_eq!(diff(home, abroad), Yields::whole(0, 2, 0, 0, 0, 0));
    assert_eq!(diff(domestic, home), Yields::ZERO);
    w.edit_player_facts(A, |facts| {
        facts
            .techs
            .insert(r.building(BuildingKind::Bank).prereq_tech.unwrap().index())
    });
    let sim = Simulator::from_snapshot(state);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(home)
            .collect::<Vec<_>>()
            .contains(&Building(BuildingKind::Bank))
    );
}

#[test]
fn holy_site_full_adjacency_and_extra_relic_yields_leave_tourism_unchanged() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        let city = found(w, A, 3);
        found(w, B, 18);
        complete(
            w,
            city,
            District {
                kind: DistrictKind::HolySite,
                plot: plot(4),
            },
        );
        w.edit_works(city, |v| {
            v.push(Work {
                slot: Slot {
                    city,
                    venue: Venue::Building(BuildingKind::Palace),
                    index: 0,
                },
                authorship: None,
                relic: Some(0),
                artifact: None,
                kind: WorkKind::Relic,
                creator: UnitId::NONE,
                movable_on: 0,
            })
        });
        city
    });
    let s = sim.state();
    assert_eq!(
        economy::district_adjacency_yields(r, s, DistrictKind::HolySite, plot(4)).faith,
        100
    );
    let c = s.cities().get(city).unwrap();
    use c6_sim::progression::works;
    let (base, t) = works::output(c);
    assert_eq!(
        works::owner_output(r, s, c),
        (base + Yields::whole(0, 0, 4, 0, 2, 2), t)
    );
}

#[test]
fn encampment_exports_the_current_majority_instead_of_the_founded_religion() {
    for founder in [false, true] {
        let (sim, (home, loss, majority)) = scenario(&[PlayerKind::Major; 3], |w| {
            poland(w);
            let home = found(w, A, 3);
            let loss = found(w, B, 9);
            let third = found(w, C, 17);
            if founder {
                found_faith(w, A, home);
            }
            let majority = found_faith(w, C, third);
            w.edit_city(home, |c| c.add_religion_pressure(majority, 10000));
            assert_eq!(
                w.state().cities().get(home).unwrap().majority_religion(),
                Some(majority)
            );
            w.claim_plot_for_city(home, plot(5));
            w.claim_plot_for_city(loss, plot(6));
            complete(
                w,
                home,
                District {
                    kind: DistrictKind::Encampment,
                    plot: plot(5),
                },
            );
            (home, loss, majority)
        });
        assert_eq!(sim.state().board().city_owner(plot(6)), Some(home));
        assert_eq!(
            sim.state().cities().get(loss).unwrap().majority_religion(),
            founder.then_some(majority)
        );
    }
}

#[test]
fn engineer_fort_at_siege_tactics_claims_land_converts_and_fortifies_the_stack() {
    let r = stock_rules();
    let tech = r.improvement(ImprovementKind::Fort).prereq_tech.unwrap();
    assert_eq!(r.tech(tech).key, "siege_tactics");
    let (mut sim, (home, loss, faith, engineer, guard, builder)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            poland(w);
            let home = found(w, A, 3);
            let loss = found(w, B, 9);
            let faith = found_faith(w, A, home);
            w.claim_plot_for_city(loss, plot(5));
            w.edit_player_facts(A, |facts| facts.techs.insert(tech.index()));
            (
                home,
                loss,
                faith,
                spawn(w, A, UnitKind::MilitaryEngineer, 4),
                spawn(w, A, UnitKind::Warrior, 4),
                spawn(w, A, UnitKind::Builder, 4),
            )
        });
    let cmd = |builder| {
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Fort,
        })
    };
    assert!(sim.validate(A, &cmd(builder)).is_err());
    sim.execute(A, cmd(engineer)).unwrap();
    let s = sim.state();
    assert_eq!(s.board().city_owner(plot(5)), Some(home));
    assert_eq!(
        s.cities().get(loss).unwrap().majority_religion(),
        Some(faith)
    );
    assert_eq!(s.units().get(guard).unwrap().fortified_turns, 2);
    assert_eq!(s.units().get(engineer).unwrap().charges, 1);
}

#[test]
fn mercantilism_and_ten_iron_unlock_training_and_knight_upgrades() {
    let r = stock_rules();
    let k = kind("polish_hussar");
    let (sim, (city, knight)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        let city = found(w, A, 3);
        found(w, B, 18);
        w.edit_player(A, |p| {
            p.set_gold(100000);
        });
        w.edit_player_facts(A, |p| {
            p.civics.insert(r.unit(k).prereq_civic.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.strategic_stock[c6_core::ResourceKind::Iron.index()] = 10;
        });
        (city, spawn(w, A, UnitKind::Knight, 3))
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&ProductionItem::Unit(k))
    );
    assert_eq!(
        economy::actions::prepare_upgrade(r, sim.state(), A, knight)
            .unwrap()
            .next_kind,
        k
    );
}

#[test]
fn hussar_pushes_intact_groups_even_when_the_defender_has_no_moves() {
    let (mut sim, (attackers, defenders)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        let mut group = |owner, kind, x| {
            let units = [
                spawn(w, owner, kind, x),
                spawn(w, owner, UnitKind::Builder, x),
                spawn(w, owner, UnitKind::MilitaryEngineer, x),
            ];
            w.link_escort(units[0], units[1]);
            w.link_escort(units[0], units[2]);
            if owner == B {
                for id in units {
                    w.edit_unit(id, |u| {
                        u.movement = MovementPoints::ZERO;
                        u.fortified_turns = 1;
                    });
                }
            }
            units
        };
        (
            group(A, kind("polish_hussar"), 7),
            group(B, UnitKind::Knight, 8),
        )
    });
    attack(&mut sim, attackers[0], 8);
    let s = sim.state();
    for (units, to) in [(attackers, plot(8)), (defenders, plot(9))] {
        assert_eq!(
            s.escort_group(units[0]).members().collect::<Vec<_>>(),
            units
        );
        for id in units {
            let u = s.units().get(id).unwrap();
            assert_eq!(u.plot, to);
            assert_eq!(u.fortified_turns, 0);
            if u.owner == B {
                assert!(u.movement.is_zero());
            }
        }
    }
}

#[test]
fn blocked_center_tries_right_before_left_then_rerolls_at_plus_ten() {
    let r = stock_rules();
    for blocked in 0..=3 {
        let (mut sim, (a, d, plots)) = scenario(&[PlayerKind::Major; 2], |w| {
            poland(w);
            found(w, A, 2);
            found(w, B, 17);
            w.set_war(A, B, true);
            let g = w.state().board().geometry();
            let plots = [Direction::East, Direction::SouthEast, Direction::NorthEast]
                .map(|dir| g.neighbor(plot(8), dir).unwrap());
            for &p in &plots[..blocked] {
                w.set_terrain(p, Terrain::Mountain, false);
            }
            (
                spawn(w, A, kind("polish_hussar"), 7),
                spawn(w, B, UnitKind::Knight, 8),
                plots,
            )
        });
        let s = sim.state();
        use c6_sim::combat::*;
        let plan = prepare_unit_attack(
            c6_sim::World::from_parts(r, s, sim.runtime()),
            A,
            a,
            AttackMode::Melee,
            plot(8),
        )
        .unwrap();
        let forecast = forecast_attack(c6_sim::World::from_parts(r, s, sim.runtime()), plan);
        let mut rng = s.rng().gameplay;
        let first = rng.below(12);
        rng.below(12);
        let (strength, roll) = if blocked == 3 {
            (forecast.attacker_strength + 10, rng.below(12))
        } else {
            (forecast.attacker_strength, first)
        };
        let damage = compute_damage(strength, forecast.defender_strength, roll as i32, 100);
        attack(&mut sim, a, 8);
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng, "{blocked}");
        let defender = s.units().get(d).unwrap();
        assert_eq!(defender.hp, 100 - damage as i16);
        assert_eq!(
            defender.plot,
            plots.get(blocked).copied().unwrap_or(plot(8))
        );
        assert_eq!(
            s.units().get(a).unwrap().plot,
            if blocked == 3 { plot(7) } else { plot(8) }
        );
    }
}

#[test]
fn retreat_captures_a_separate_civilian_but_never_takes_the_linked_support() {
    let (mut sim, (a, d, engineer, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        let a = spawn(w, A, kind("polish_hussar"), 7);
        let d = spawn(w, B, UnitKind::Knight, 8);
        let e = spawn(w, B, UnitKind::MilitaryEngineer, 8);
        w.link_escort(d, e);
        (a, d, e, spawn(w, B, UnitKind::Builder, 8))
    });
    attack(&mut sim, a, 8);
    let s = sim.state();
    for id in [d, engineer] {
        assert_eq!(s.units().get(id).unwrap().plot, plot(9));
    }
    assert!(s.units().get(builder).is_none());
    assert!(
        s.units()
            .iter()
            .any(|(_, u)| u.kind == UnitKind::Builder && u.owner == A && u.plot == plot(8))
    );
}

#[test]
fn edge_of_map_and_lost_damage_comparison_neither_push_nor_reroll() {
    for (x, unit) in [(23, UnitKind::Knight), (8, kind("tank"))] {
        let (mut sim, (a, d)) = scenario(&[PlayerKind::Major; 2], |w| {
            poland(w);
            found(w, A, 2);
            found(w, B, 17);
            w.set_war(A, B, true);
            (
                spawn(w, A, kind("polish_hussar"), x - 1),
                spawn(w, B, unit, x),
            )
        });
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        attack(&mut sim, a, x);
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng);
        assert_eq!(s.units().get(a).unwrap().plot, plot(x - 1));
        assert_eq!(s.units().get(d).unwrap().plot, plot(x));
    }
}

#[test]
fn lethal_blocked_retreat_keeps_primary_attack_xp_and_position() {
    let (mut sim, (a, d)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        let a = spawn(w, A, kind("polish_hussar"), 7);
        let d = spawn(w, B, UnitKind::Knight, 8);
        w.edit_unit(d, |u| {
            u.hp = 72;
            u.level = 2;
        });
        for dir in [Direction::East, Direction::NorthEast, Direction::SouthEast] {
            let p = w.state().board().geometry().neighbor(plot(8), dir).unwrap();
            w.set_terrain(p, Terrain::Mountain, false);
        }
        w.set_gameplay_rng(
            (1..=10000)
                .map(c6_core::StockRng::from_seed)
                .find(|&rng| {
                    let mut rolls = rng;
                    let primary = rolls.below(12);
                    rolls.below(12);
                    primary == 0 && rolls.below(12) == 11
                })
                .unwrap(),
        );
        (a, d)
    });
    let score = sim.state().players().get(A).unwrap().ages.era_score;
    attack(&mut sim, a, 8);
    assert!(sim.state().units().get(d).is_none());
    // The primary result did not kill the higher-level defender.
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, score);
    let u = sim.state().units().get(a).unwrap();
    assert_eq!(u.plot, plot(7));
    assert_eq!(u.xp, 4);
}

#[test]
fn neutral_fort_has_no_bombing_city_and_grants_two_turns_on_entry_until_pillaged() {
    let r = stock_rules();
    let (mut sim, (engineer, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        poland(w);
        found(w, A, 3);
        found(w, B, 18);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.improvement(ImprovementKind::Fort)
                    .prereq_tech
                    .unwrap()
                    .index(),
            )
        });
        (
            spawn(w, A, UnitKind::MilitaryEngineer, 6),
            spawn(w, A, UnitKind::Warrior, 5),
        )
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder: engineer,
            improvement: ImprovementKind::Fort,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().board().owner(plot(5)), None);
    for pillaged in [false, true] {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_improvement_pillaged(plot(6), pillaged);
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(6),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().units().get(guard).unwrap().fortified_turns,
            if pillaged { 0 } else { 2 }
        );
    }
}
