use super::*;
use c6_core::DistrictId;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_rules::{GovernorKind, GovernorPromotion};
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::combat::{CombatTarget, compute_damage};
use c6_sim::state::{District, ProductionItem, ProductionOrder};
use c6_sim::{CityOrder, CombatOrder, MovementOrder};

pub(super) fn fort(w: &mut WorldMut<'_>, city: CityId) -> DistrictId {
    let center = w.state().board().district(plot(7)).unwrap();
    let template = *w.state().districts().get(center).unwrap();
    w.insert_district(District {
        city,
        plot: plot(6),
        kind: DistrictKind::Encampment,
        hp: 100,
        max_hp: 100,
        ..template
    })
}

#[test]
fn melee_breaks_a_fort_after_ranged_depletion_and_captures_its_occupants() {
    let (mut sim, (city, site, soldier, archer, guard, civilian)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 7);
            let site = fort(w, city);
            w.edit_district(site, |d| d.hp = 1);
            w.add_city_building(city, BuildingKind::Barracks);
            w.set_war(A, B, true);
            (
                city,
                site,
                spawn(w, A, UnitKind::Infantry, 5),
                spawn(w, A, UnitKind::Archer, 4),
                spawn(w, B, UnitKind::Warrior, 6),
                spawn(w, B, UnitKind::Builder, 6),
            )
        });
    for (unit, mode) in [(archer, AttackMode::Ranged), (soldier, AttackMode::Melee)] {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let option = v
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(6))
            .unwrap();
        assert_eq!(option.target, CombatTarget::District(site));
        assert_eq!(option.forecast.pillaged, mode == AttackMode::Melee);
        assert!(
            !v.iter_legal_step_moves(soldier)
                .collect::<Vec<_>>()
                .contains(&plot(6))
        );
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                mode,
                plot: plot(6),
            }),
        )
        .unwrap();
        let s = sim.state();
        assert_eq!(s.districts().get(site).unwrap().hp, 0);
        if mode == AttackMode::Ranged {
            assert!(!s.districts().get(site).unwrap().pillaged);
            assert_eq!(s.units().get(guard).unwrap().hp, 100);
        }
    }
    let s = sim.state();
    assert!(s.districts().get(site).unwrap().pillaged);
    assert!(
        !s.cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::Barracks)
    );
    assert!(s.units().get(guard).is_none());
    assert!(s.units().get(civilian).is_none());
    let new = *s.players().get(A).unwrap().units.last().unwrap();
    assert_eq!(s.captured_from(new), Some(B));
    assert_eq!(s.units().get(new).unwrap().kind, UnitKind::Builder);
    let u = s.units().get(soldier).unwrap();
    assert_eq!((u.plot, u.xp), (plot(6), 3));
    assert_eq!(s.cities().get(city).unwrap().owner, B);
}

#[test]
fn undefended_fort_blocks_steps_but_accepts_naval_ranged_attacks() {
    let r = stock_rules();
    let ship = r.units.iter().find(|d| d.key == "quadrireme").unwrap().kind;
    for pillaged in [false, true] {
        let (mut sim, (site, boat, soldier)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 7);
            let site = fort(w, city);
            w.edit_district(site, |d| d.pillaged = pillaged);
            w.set_war(A, B, true);
            w.set_terrain(plot(5), Terrain::Coast, false);
            let soldier = spawn(w, A, UnitKind::Infantry, 4);
            let approach = w
                .state()
                .board()
                .geometry()
                .neighbors_raw(plot(6))
                .into_iter()
                .find(|p| p.index() < plot(0).index())
                .unwrap();
            w.move_unit(soldier, approach);
            (site, spawn(w, A, ship, 5), soldier)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.iter_legal_step_moves(soldier)
                .collect::<Vec<_>>()
                .contains(&plot(6)),
            pillaged
        );
        assert_eq!(v.can_attack(boat, AttackMode::Ranged, plot(6)), !pillaged);
        if !pillaged {
            let mut rng = sim.state().rng().gameplay;
            rng.below(12);
            rng.below(12);
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker: boat,
                    mode: AttackMode::Ranged,
                    plot: plot(6),
                }),
            )
            .unwrap();
            assert_eq!(sim.state().rng().gameplay, rng);
            assert!(sim.state().districts().get(site).unwrap().hp < 100);
        }
    }
}

#[test]
fn melee_district_rolls_retaliation_then_garrison_then_walls() {
    let (mut sim, (site, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 7);
        let site = fort(w, city);
        w.set_war(A, B, true);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        spawn(w, A, UnitKind::SiegeTower, 5);
        (site, spawn(w, A, UnitKind::Warrior, 5))
    });
    let f = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_attacks(unit)
        .find(|a| a.target_plot == plot(6))
        .unwrap()
        .forecast;
    // Militia, walls, Encampment and the host city’s Palace.
    assert_eq!(f.defender_strength, 10 + 3 + 2 + 3);
    let mut rng = sim.state().rng().gameplay;
    let counter = compute_damage(
        f.defender_strength,
        f.attacker_strength,
        rng.below(12) as i32,
        100,
    );
    let garrison = compute_damage(
        f.attacker_strength,
        f.defender_strength,
        rng.below(12) as i32,
        100,
    );
    let wall = compute_damage(
        f.attacker_strength,
        f.defender_strength,
        rng.below(12) as i32,
        100,
    ) * 15
        / 100;
    attack(&mut sim, unit, 6);
    assert_eq!(rng, sim.state().rng().gameplay);
    let d = sim.state().districts().get(site).unwrap();
    assert_eq!(
        (100 - d.hp, 100 - d.outer_hp),
        (garrison as i16, wall as i16)
    );
    assert_eq!(
        100 - sim.state().units().get(unit).unwrap().hp,
        counter as i16
    );
}

#[test]
fn capturing_a_center_clears_its_fort_garrison_and_removes_walls() {
    let (mut sim, (city, unit, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 7);
        found(w, B, 16);
        fort(w, city);
        w.set_war(A, B, true);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.hp = 1;
            c.outer_max_hp = 100;
        });
        (
            city,
            spawn(w, A, UnitKind::Infantry, 8),
            spawn(w, B, UnitKind::Warrior, 6),
        )
    });
    attack(&mut sim, unit, 7);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.owner, c.outer_max_hp), (A, 0));
    assert!(!c.has_building(BuildingKind::AncientWalls));
    assert!(s.units().get(guard).is_none());
    assert_eq!(s.units().get(unit).unwrap().xp, 10);
}

#[test]
fn siege_needs_every_open_approach_and_defense_logistics_protects_each_district() {
    for (sea, victor, fallout) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, false, true),
    ] {
        let (mut sim, (city, center, site)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 7);
            let center = w.state().board().district(plot(7)).unwrap();
            let site = fort(w, city);
            found(w, B, 15);
            w.set_war(A, B, true);
            w.edit_city(city, |c| {
                c.hp = 120;
                c.outer_max_hp = 100;
                c.outer_hp = 50;
                c.queue.push(ProductionOrder {
                    item: ProductionItem::Unit(UnitKind::Warrior),
                    cost: 100000,
                    progress: 500,
                    fraction: 0,
                });
            });
            w.edit_district(site, |d| d.hp = 60);
            {
                w.edit_player(A, |p| {
                    p.set_current_tech(Some(c6_core::TechKind::Rocketry));
                    p.set_current_civic(Some(stock_rules().civics.last().unwrap().kind));
                });
                if victor {
                    let g = GovernorKind::Victor;
                    w.edit_governors(A, |gov, assignments| {
                        assignments[g as usize] = city;

                        gov.earned[g as usize] = 1 | GovernorPromotion::DefenseLogistics.bit();
                        gov.sites.push((g, city, g.turns_to_establish()));
                    });
                }
            }
            spawn(w, B, UnitKind::Warrior, 8);
            spawn(w, B, UnitKind::Warrior, 6);
            if sea {
                let water = w
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(plot(7))
                    .into_iter()
                    .find(|p| p.index() < plot(0).index())
                    .unwrap();
                w.set_terrain(water, Terrain::Coast, false);
            }
            if fallout {
                w.set_fallout(plot(7), 10);
            }
            (city, center, site)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.own_district(center)
                .map(|_| c6_sim::combat::besieged(sim.world(), center)),
            Some(!sea && !victor)
        );
        assert_eq!(
            v.own_district(site)
                .map(|_| c6_sim::combat::besieged(sim.world(), site)),
            Some(!victor)
        );
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .own_district(site)
                .map(|_| c6_sim::combat::besieged(sim.world(), site)),
            None
        );
        sim.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut sim);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            c.hp,
            if (sea || victor) && !fallout {
                140
            } else {
                120
            }
        );
        assert_eq!(c.outer_hp, 50);
        assert_eq!(
            sim.state().districts().get(site).unwrap().hp,
            if victor { 80 } else { 60 }
        );
    }
}

#[test]
fn city_and_district_strikes_use_live_outer_damage_and_only_trained_ranged_strength() {
    use c6_sim::combat::strikes::Site;
    for ranged in [0, 30] {
        let (sim, (city, site, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 7);
            let site = fort(w, city);
            found(w, B, 16);
            w.set_war(A, B, true);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 0;
            });
            w.edit_district(site, |d| {
                d.outer_max_hp = 100;
                d.strikes_remaining = 1;
                d.outer_hp = if ranged == 0 { 100 } else { 50 };
            });
            w.edit_player(A, |player| player.highest_melee_strength = 75);
            w.edit_player(A, |player| player.highest_ranged_strength = ranged);
            (city, site, spawn(w, B, UnitKind::Warrior, 5))
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.forecast_strike(Site::City(city), enemy).is_none());
        let f = v.forecast_strike(Site::District(site), enemy).unwrap();
        assert_eq!(f.attacker_strength, if ranged == 0 { 3 } else { 25 });
    }
}

#[test]
fn ranged_district_penalty_depends_on_domain_even_for_recon() {
    let r = stock_rules();
    for (key, terrain, penalty) in [
        ("skirmisher", Terrain::Grassland, 17),
        ("quadrireme", Terrain::Coast, 0),
    ] {
        let def = r.units.iter().find(|d| d.key == key).unwrap();
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 7);
            fort(w, city);
            w.set_war(A, B, true);
            w.set_terrain(plot(5), terrain, false);
            spawn(w, A, def.kind, 5)
        });
        let f = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(6))
            .unwrap()
            .forecast;
        assert_eq!(f.attacker_strength, i32::from(def.ranged) - penalty);
    }
}

#[test]
fn bombardment_and_fort_return_fire_record_the_original_opponent_at_the_target() {
    use c6_sim::state::archaeology::Source;
    let (mut sim, (site, enemy, catapult)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 7);
        let site = fort(w, home);
        w.edit_district(site, |d| d.strikes_remaining = 1);
        let enemy = found(w, B, 14);
        w.set_war(A, B, true);
        w.edit_city(home, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 100;
        });
        w.set_terrain(plot(5), Terrain::Coast, false);
        let boat = spawn(w, B, UnitKind::Galley, 5);
        w.edit_unit(boat, |u| u.hp = 1);
        let enemy_center = w.state().board().district(plot(14)).unwrap();
        let template = *w.state().districts().get(enemy_center).unwrap();
        w.insert_district(District {
            city: enemy,
            plot: plot(13),
            kind: DistrictKind::Encampment,
            hp: 100,
            max_hp: 100,
            ..template
        });
        (site, boat, spawn(w, A, UnitKind::Catapult, 12))
    });
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: catapult,
            mode: AttackMode::Bombard,
            plot: plot(13),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Combat(CombatOrder::Strike(StrikeSite::District(site), enemy)),
    )
    .unwrap();
    let records = &sim.state().archaeology().moments;
    assert_eq!(records.len(), 2);
    for (record, source, p) in [
        (records[0], Source::Battle, 13),
        (records[1], Source::Shipwreck, 5),
    ] {
        assert_eq!(
            (
                record.actor,
                record.opponent.unwrap().0,
                record.plot,
                record.source
            ),
            (A, B, plot(p), source)
        );
    }
}

#[test]
fn siege_can_move_and_fire_if_the_firing_tile_grants_extra_movement_or_crew_is_expert() {
    let r = stock_rules();
    for (origin, logistics, expert, can_fire) in [
        (3, false, false, false),
        (3, true, false, true),
        (4, true, false, false),
        (4, false, true, true),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 15);
            spawn(w, A, UnitKind::Scout, 7);
            spawn(w, B, UnitKind::Archer, 6);
            w.set_war(A, B, true);
            let unit = spawn(w, A, UnitKind::Catapult, origin);
            if logistics {
                w.edit_player(A, |player| {
                    *player.active_policies_mut() = vec![
                        r.policies
                            .iter()
                            .find(|p| p.key == "logistics")
                            .unwrap()
                            .kind,
                    ]
                });
            }
            if expert {
                let promotion = r
                    .promotions
                    .iter()
                    .find(|p| p.key == "expert_crew")
                    .unwrap()
                    .kind;
                w.edit_unit(unit, |u| {
                    u.promotions.insert(promotion.index());
                });
            }
            unit
        });
        let firing = plot(origin + 1);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.spatial_queries(Default::default())
                .attack_origins(unit, AttackMode::Bombard, plot(6), 1)
                .contains(&firing),
            can_fire,
            "from {origin}, logistics={logistics}, expert={expert}"
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: firing }),
        )
        .unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_attack(unit, AttackMode::Bombard, plot(6)), can_fire);
        assert_eq!(
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    mode: AttackMode::Bombard,
                    plot: plot(6)
                })
            )
            .is_ok(),
            can_fire
        );
    }
}

#[test]
fn original_capitals_decide_domination_even_while_the_rival_survives() {
    let (mut sim, (home, capital, remaining, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let capital = found(w, B, 8);
        let remaining = found(w, B, 16);
        w.edit_city(capital, |c| c.hp = 1);
        w.set_war(A, B, true);
        (home, capital, remaining, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, attacker, 8);
    assert_eq!(sim.state().victory(), None);
    let bytes = bincode::serialize(&sim.snapshot()).unwrap();
    let mut resumed = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    for branch in [&mut sim, &mut resumed] {
        branch
            .execute(
                A,
                Command::City(CityOrder::ResolveCapture {
                    city: capital,
                    disposition: Choice::Keep,
                }),
            )
            .unwrap();
        let s = branch.state();
        assert!(s.players().get(B).unwrap().alive);
        assert_eq!(s.cities().get(remaining).unwrap().owner, B);
        let victory = s.victory().unwrap();
        assert_eq!(
            (victory.kind, victory.winner),
            (c6_sim::state::VictoryKind::Domination, A)
        );
        for (pid, id) in [(A, home), (B, capital)] {
            assert_eq!(s.players().get(pid).unwrap().original_capital, id);
            assert_eq!(s.cities().get(id).unwrap().owner, victory.winner);
        }
    }
    assert_eq!(sim.state(), resumed.state());
}
