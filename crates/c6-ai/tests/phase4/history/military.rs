use super::*;
use c6_core::{CivicKind, UnitKind};
use c6_rules::{Leader, MilitaryFormation::*, great_people::individuals};
use c6_sim::espionage::Order;
use c6_sim::state::ProductionItem;

#[test]
fn first_domain_and_strategic_cost_stack_and_dedupe_independently() {
    let r = stock_rules();
    let legion = r
        .leader(Some(Leader::Trajan))
        .unwrap()
        .unit(UnitKind::Swordsman);
    scenario(&[PlayerKind::Major; 2], |w| {
        for (owner, x, expected) in [(A, 2, [6, 0, 3, 7]), (B, 18, [1, 0, 2, 4])] {
            let home = found(w, owner, x);
            w.set_terrain(plot(x + 1), Terrain::Coast, false);

            if owner == A {
                w.edit_player_facts(owner, |p| p.leader = Some(Leader::Trajan));
                w.edit_player(owner, |p| {
                    p.unique_units.insert(legion.index());
                });
            }
            w.edit_player(owner, |player| player.strategic_stock.fill(100));
            let melee = if owner == A {
                legion
            } else {
                UnitKind::Swordsman
            };
            for (kind, points) in [melee, melee, UnitKind::Galley, UnitKind::Fighter]
                .into_iter()
                .zip(expected)
            {
                let before = score(w.state(), owner);
                economy::complete_item(w, home, ProductionItem::Unit(kind));
                assert_eq!(
                    score(w.state(), owner),
                    before + points,
                    "{}",
                    r.unit(kind).key
                );
                let id = *w
                    .state()
                    .players()
                    .get(owner)
                    .unwrap()
                    .units
                    .last()
                    .unwrap();
                assert_eq!(w.state().units().get(id).unwrap().kind, kind);
                w.remove_unit(id);
            }
        }
    });
}

#[test]
fn fleets_armadas_corps_and_armies_have_distinct_world_firsts_even_in_future_era() {
    for (naval, army) in [(true, true), (true, false), (false, true), (false, false)] {
        let (sim, pairs) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_world_era(Future);
            [(A, 2), (B, 18)].map(|(owner, x)| {
                found(w, owner, x);
                w.edit_player_facts(owner, |facts| {
                    facts.civics.insert(
                        (if army {
                            CivicKind::Mobilization
                        } else {
                            CivicKind::Nationalism
                        })
                        .index(),
                    )
                });
                let kind = if naval {
                    UnitKind::Galley
                } else {
                    UnitKind::Warrior
                };
                if naval {
                    for dx in [1, 2] {
                        w.set_terrain(plot(x + dx), Terrain::Coast, false);
                    }
                }
                let primary = spawn(w, owner, kind, x + 1);
                if army {
                    w.edit_unit(primary, |u| u.formation = Corps);
                }
                (owner, primary, spawn(w, owner, kind, x + 2))
            })
        });
        let mut state = sim.snapshot();
        for ((owner, primary, reinforcement), points) in pairs.into_iter().zip([2, 1]) {
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .set_active_player(owner);
            let before = score(&state, owner);
            let mut sim = Simulator::from_snapshot(state);
            sim.execute(
                owner,
                Command::Unit(UnitOrder::MergeUnits {
                    primary,
                    reinforcement,
                }),
            )
            .unwrap();
            assert_eq!(score(sim.state(), owner), before + points);
            state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
        }
    }
}

#[test]
fn promotion_thresholds_use_one_based_level_for_units_and_spies() {
    let r = stock_rules();
    let (mut sim, units) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        [2, 3, 3, 4]
            .into_iter()
            .enumerate()
            .map(|(i, level)| {
                let unit = spawn(w, A, UnitKind::Warrior, 4 + i as u32);
                w.edit_unit(unit, |u| {
                    u.level = level;
                    u.xp = u.xp_for_next_level();
                });
                unit
            })
            .collect::<Vec<_>>()
    });
    for (unit, points) in units.into_iter().zip([0, 1, 1, 0]) {
        let before = score(sim.state(), A);
        sim.execute(
            A,
            Command::Unit(UnitOrder::PromoteUnit {
                unit,
                promotion: c6_core::PromotionKind::Battlecry,
            }),
        )
        .unwrap();
        assert_eq!(score(sim.state(), A), before + points);
    }
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.unit_class == c6_rules::UnitClass::Spy)
        .unwrap()
        .kind;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_spies(A, |agents| {
            for rank in [1, 2, 2] {
                let mut agent = c6_sim::state::espionage::Spy {
                    rank,
                    ..Default::default()
                };
                agent.choices.insert(promotion.index());
                agents.push(Some(agent));
            }
        });
    for (spy, points) in [(0, 0), (1, 2), (2, 1)] {
        let before = score(&state, A);
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, Command::Espionage(Order::Promote { spy, promotion }))
            .unwrap();
        assert_eq!(score(sim.state(), A), before + points);
        state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    }
}

#[test]
fn commander_credit_precedes_level_and_formation_and_uses_nearest_uncredited_individual() {
    let r = stock_rules();
    for naval in [true, false] {
        let names = if naval {
            ["artemisia", "gaius_duilius"]
        } else {
            ["hannibal_barca", "sun_tzu"]
        };
        let people = names.map(|name| individuals().find(|(_, d)| d.key == name).unwrap().0);
        let (sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            if naval {
                for x in 3..=6 {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
            }
            let kind = if naval {
                r.units.iter().find(|d| d.key == "quadrireme").unwrap().kind
            } else {
                UnitKind::Swordsman
            };
            for (person, x) in people.into_iter().zip([3, 4]) {
                let gp = spawn(
                    w,
                    A,
                    if naval {
                        UnitKind::GreatAdmiral
                    } else {
                        UnitKind::GreatGeneral
                    },
                    x,
                );
                w.great_people_mut()
                    .past
                    .push(c6_sim::state::great_people::Past {
                        cost: 0,
                        person,
                        turn: 1,
                        recipient: Some((A, gp)),
                    });
            }
            let victim = spawn(
                w,
                B,
                if naval {
                    UnitKind::Galley
                } else {
                    UnitKind::Warrior
                },
                6,
            );
            w.edit_unit(victim, |u| {
                u.hp = 1;
                u.level = 2;
                u.formation = Corps;
            });
            spawn(w, A, kind, 5)
        });
        let original = sim.snapshot();
        for (used, level, points) in [(0, 2, 2), (1, 2, 2), (2, 2, 3), (2, 1, 1)] {
            let mut state = original.clone();
            let victim = state.players().get(B).unwrap().units[0];
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            for &id in people.iter().rev().take(used) {
                w.remember_moment(A, MomentKey::CommanderVictory(id));
            }
            w.edit_unit(victim, |u| u.level = level);
            // Melee advances to 6 before history runs, putting the second
            // general at 3 out of range. A ranged attacker remains at 5.
            let points = if !naval && used == 1 { 3 } else { points };
            let before = score(&state, A);
            let mut sim = Simulator::from_snapshot(state);
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    plot: plot(6),
                    mode: if naval {
                        AttackMode::Ranged
                    } else {
                        AttackMode::Melee
                    },
                }),
            )
            .unwrap();
            assert!(sim.state().units().get(victim).is_none());
            assert_eq!(score(sim.state(), A), before + points);
            if points == 2 {
                assert!(
                    sim.state()
                        .history()
                        .contains(&(A, MomentKey::CommanderVictory(people[1 - used])))
                );
            }
        }
    }
}
