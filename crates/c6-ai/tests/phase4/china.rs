use super::*;
use c6_core::Yields;
use c6_core::{BuildingKind, ImprovementKind, PromotionKind, TechKind, UnitKind};
use c6_rules::{Era, Feature, Leader};
use c6_sim::state::{ProductionItem as Item, climate::Lowland};

fn qin(w: &mut WorldMut<'_>) {
    w.player_facts_mut(A).unwrap().leader = Some(Leader::QinShiHuang);
}
fn start(sim: &mut Simulator, city: CityId, item: Item) {
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
}
fn edit(sim: &Simulator, change: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state = sim.snapshot();
    change(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()));
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap())
}

#[test]
fn masonry_adds_the_canal_without_changing_ordinary_placement_or_steam_power() {
    let r = stock_rules();
    let kind = r.districts.iter().find(|d| d.key == "canal").unwrap().kind;
    let item = Item::District {
        kind,
        plot: plot(3),
    };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let legal = |w: &WorldMut<'_>| economy::can_produce(r, w.state(), city, item).is_ok();
        qin(w);
        assert!(!legal(w));
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Masonry.index());
        assert!(legal(w));
        w.set_terrain(plot(4), Terrain::Ocean, false);
        assert!(!legal(w));
        w.set_terrain(plot(4), Terrain::Coast, false);
        city
    });
    let ordinary = edit(&sim, |w| w.player_facts_mut(A).unwrap().leader = None);
    assert!(economy::can_produce(r, ordinary.state(), city, item).is_err());
    let steam = edit(&ordinary, |w| {
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::SteamPower.index());
    });
    assert!(economy::can_produce(r, steam.state(), city, item).is_ok());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&item)
    );
    start(&mut sim, city, item);
    assert!(sim.state().board().district(plot(3)).is_some());
}

#[test]
fn wall_requires_open_frontier_and_allows_bends_but_never_triangles_or_branches() {
    let r = stock_rules();
    let wall = r
        .improvements
        .iter()
        .find(|d| d.key == "great_wall")
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        let target = plot(4);
        w.claim_plot_for_city(city, target);
        let unit = spawn(w, A, UnitKind::Builder, 4);
        let legal =
            |w: &WorldMut<'_>| economy::can_build_improvement(r, w.state(), A, unit, wall).is_ok();
        qin(w);
        assert!(!legal(w));
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Masonry.index());
        w.player_facts_mut(A).unwrap().leader = None;
        assert!(!legal(w));
        qin(w);
        w.set_terrain(target, Terrain::Snow, true);
        assert!(legal(w));
        w.set_feature(target, Feature::VolcanicSoil);
        assert!(legal(w));
        let ring = w.state().board().geometry().neighbors_raw(target);
        for mask in 0..64u8 {
            for (k, &p) in ring.iter().enumerate() {
                w.set_improvement(
                    p,
                    if mask & (1 << k) == 0 {
                        ImprovementKind::NONE
                    } else {
                        wall
                    },
                );
            }
            let triangle = (0..6).any(|k| mask & (1 << k) != 0 && mask & (1 << ((k + 1) % 6)) != 0);
            assert_eq!(legal(w), mask.count_ones() <= 2 && !triangle, "{mask:06b}");
        }
        for p in ring {
            w.set_improvement(p, ImprovementKind::NONE);
        }
        w.set_improvement(plot(5), wall);
        w.set_improvement(plot(6), wall);
        assert!(legal(w));
        let east = w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(5))
            .into_iter()
            .find(|&p| p != plot(6) && w.state().board().geometry().distance(p, target) == 2)
            .unwrap();
        w.set_improvement(east, wall);
        w.set_improvement_pillaged(east, true);
        assert!(!legal(w));
        w.set_improvement(east, ImprovementKind::NONE);
        assert!(legal(w));
        for p in ring {
            if w.state().board().owner(p) != Some(A) {
                w.claim_plot_for_city(city, p);
            }
        }
        assert!(!legal(w));
    });
}

#[test]
fn wall_build_fortifies_the_guard_and_castles_culture_becomes_flight_tourism() {
    let r = stock_rules();
    let wall = r
        .improvements
        .iter()
        .find(|d| d.key == "great_wall")
        .unwrap();
    assert_eq!(
        (
            wall.defense_bonus,
            wall.plunder_amount,
            wall.disaster_resistant
        ),
        (4, 50, true)
    );
    let (mut sim, (builder, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        qin(w);
        let city = found(w, A, 2);
        found(w, B, 17);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Masonry.index());
        w.claim_plot_for_city(city, plot(4));
        w.set_improvement(plot(4), wall.kind);
        (
            spawn(w, A, UnitKind::Builder, 3),
            spawn(w, A, UnitKind::Warrior, 3),
        )
    });
    let tile = |s: &GameState| economy::plot_yields(r, s, plot(3), Some(A));
    let base = tile(sim.state());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .legal_improvements(builder)
            .contains(&wall.kind)
    );
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: wall.kind,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(guard).unwrap().fortified_turns, 2);
    assert_eq!(tile(sim.state()) - base, Yields::whole(0, 0, 4, 0, 0, 0));
    let castles = edit(&sim, |w| {
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Castles.index());
    });
    assert_eq!(
        tile(castles.state()) - base,
        Yields::whole(0, 0, 4, 0, 2, 0)
    );
    let tourism =
        |s: &Simulator| c6_sim::progression::culture::player_tourism_per_turn(r, s.state(), A);
    let flight = edit(&castles, |w| {
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Flight.index());
    });
    assert_eq!(tourism(&flight), tourism(&castles) + 4);
    let pillaged = edit(&flight, |w| w.set_improvement_pillaged(plot(4), true));
    assert_eq!(tourism(&pillaged), tourism(&castles));
    assert_eq!(
        tile(pillaged.state()) - base,
        Yields::whole(0, 0, 2, 0, 0, 0)
    );
}

#[test]
fn engineer_must_stand_on_the_active_barrier_and_uses_current_lowland_price() {
    let r = stock_rules();
    let barrier = r
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap()
        .kind;
    let (mut sim, (city, unit, builder, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Computers.index());
        w.set_lowland(plot(1), Lowland::OneMeter);
        (
            city,
            spawn(w, A, UnitKind::MilitaryEngineer, 2),
            spawn(w, A, UnitKind::Builder, 2),
            spawn(w, A, UnitKind::MilitaryEngineer, 3),
        )
    });
    let cmd = |unit| Command::Unit(UnitOrder::BuildingProduction { unit });
    start(&mut sim, city, Item::Building(BuildingKind::Monument));
    assert!(sim.validate(A, &cmd(unit)).is_err());
    start(&mut sim, city, Item::Building(barrier));
    let mut sim = edit(&sim, |w| w.set_lowland(plot(3), Lowland::TwoMeters));
    for (id, valid) in [(unit, true), (builder, false), (other, false)] {
        assert_eq!(
            c6_sim::economy::district_charge::prepare_building(sim.rules(), sim.state(), A, id,)
                .is_some(),
            valid
        );
        assert_eq!(sim.validate(A, &cmd(id)).is_ok(), valid);
    }
    sim.execute(A, cmd(unit)).unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].progress,
        3200
    );
    let engineer = sim.state().units().get(unit).unwrap();
    assert_eq!(engineer.charges, 1);
    assert!(engineer.movement.is_zero() && sim.validate(A, &cmd(unit)).is_err());
    let mut sim = edit(&sim, |w| {
        w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
        w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    });
    sim.execute(A, cmd(unit)).unwrap();
    assert!(sim.state().units().get(unit).is_none());
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(barrier)
    );
}

fn wonder(key: &str, kind: UnitKind) -> (Simulator, CityId, UnitId, Item) {
    let r = stock_rules();
    let d = r.wonders.iter().find(|d| d.key == key).unwrap();
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        qin(w);
        let city = found(w, A, 2);
        found(w, B, 17);
        let p = w.player_facts_mut(A).unwrap();
        if let Some(t) = d.prereq_tech {
            p.techs.insert(t.index());
        }
        if let Some(k) = d.prereq_civic {
            p.civics.insert(k.index());
        }
        match key {
            "oracle" => w.set_terrain(plot(3), Terrain::Grassland, true),
            "petra" | "pyramids" => w.set_terrain(plot(3), Terrain::Desert, false),
            "chichen_itza" => w.set_feature(plot(3), Feature::Rainforest),
            _ => unreachable!(),
        }
        (city, spawn(w, A, kind, 3))
    });
    let item = Item::Wonder {
        kind: d.kind,
        plot: plot(3),
    };
    start(&mut sim, city, item);
    (sim, city, unit, item)
}

#[test]
fn first_emperor_spends_a_single_charge_only_on_active_ancient_or_classical_wonders() {
    for (key, kind, valid) in [
        ("oracle", UnitKind::Builder, true),
        ("petra", UnitKind::MilitaryEngineer, true),
        ("chichen_itza", UnitKind::Builder, false),
        ("petra", UnitKind::Warrior, false),
    ] {
        let (mut sim, city, unit, item) = wonder(key, kind);
        let cmd = Command::Unit(UnitOrder::WonderProduction { unit });
        let check = |sim: &Simulator, ok| {
            assert_eq!(
                c6_sim::economy::district_charge::prepare_wonder(sim.rules(), sim.state(), A, unit)
                    .is_some(),
                ok,
                "{key}"
            );
            assert_eq!(sim.validate(A, &cmd).is_ok(), ok);
        };
        check(&sim, valid);
        if !valid {
            continue;
        }
        check(
            &edit(&sim, |w| w.player_facts_mut(A).unwrap().leader = None),
            false,
        );
        check(&edit(&sim, |w| w.edit_unit(unit, |u| u.charges = 0)), false);
        start(&mut sim, city, Item::Building(BuildingKind::Monument));
        check(&sim, false);
        start(&mut sim, city, item);
        let before = sim.state().units().get(unit).unwrap().charges;
        sim.execute(A, cmd.clone()).unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert!(u.movement.is_zero());
        assert_eq!(u.charges, before - 1);
        let order = sim.state().cities().get(city).unwrap().queue[0];
        assert_eq!(order.progress, order.cost * 15 / 100);
        check(&sim, false);
    }
}

#[test]
fn finishing_charge_draws_tech_then_civic_from_prerequisite_era_and_keeps_standard_triggers() {
    let r = stock_rules();
    let (sim, city, unit, item) = wonder("oracle", UnitKind::Builder);
    let Item::Wonder { kind, .. } = item else {
        unreachable!()
    };
    let mut sim = edit(&sim, |w| {
        w.edit_unit(unit, |u| u.charges = 1);
        w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
    });
    let mut rng = sim.state().rng().gameplay;
    // Completing the wonder draws two border annexations before the era grants.
    for _ in 0..2 {
        rng.below(1);
    }
    let p = sim.state().players().get(A).unwrap();
    let mut techs = r
        .techs
        .iter()
        .filter(|d| {
            d.era == Era::Ancient
                && d.has_boost
                && !p.has_tech(d.kind)
                && !p.tech_boosts.contains(d.kind.index())
        })
        .collect::<Vec<_>>();
    let mut civics = r
        .civics
        .iter()
        .filter(|d| {
            d.era == Era::Ancient
                && d.has_boost
                && !p.has_civic(d.kind)
                && !p.civic_boosts.contains(d.kind.index())
        })
        .collect::<Vec<_>>();
    techs.sort_by_key(|d| d.collection_index);
    civics.sort_by_key(|d| d.collection_index);
    let t = techs[rng.draw_index(techs.len())];
    let c = civics[rng.draw_index(civics.len())];
    sim.execute(A, Command::Unit(UnitOrder::WonderProduction { unit }))
        .unwrap();
    let s = sim.state();
    assert_eq!(s.rng().gameplay, rng);
    assert!(s.units().get(unit).is_none());
    assert_eq!(s.wonder_city(kind), Some(city));
    assert_eq!(s.cities().get(city).unwrap().production_overflow, 0);
    let p = s.players().get(A).unwrap();
    assert!(p.tech_boosts.contains(t.kind.index()));
    assert!(p.civic_boosts.contains(c.kind.index()));
    assert!(
        p.civic_boosts
            .contains(r.boosts.as_ref().unwrap().wonder.index())
    );
    let amount = |cost: i32| cost * ((cost * 40 / 100 * 256 / cost) * 100 + 10 * 256) / 25600 * 100;
    assert_eq!(p.tech_progress[t.kind.index()], amount(t.cost));
    assert_eq!(p.civic_progress[c.kind.index()], amount(c.cost));
}

#[test]
fn no_fallback_to_another_era_and_pyramids_charge_grant_precedes_contributor_exhaustion() {
    let r = stock_rules();
    let (sim, city, unit, _) = wonder("pyramids", UnitKind::Builder);
    let mut sim = edit(&sim, |w| {
        let p = w.player_mut(A).unwrap();
        for d in &r.techs {
            if d.era == Era::Ancient && d.has_boost {
                p.tech_boosts.insert(d.kind.index());
            }
        }
        for d in &r.civics {
            if d.era == Era::Ancient {
                let p = w.player_facts_mut(A).unwrap();
                p.civics.insert(d.kind.index());
            }
        }
        w.edit_unit(unit, |u| u.charges = 1);
        w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
    });
    let mut rng = sim.state().rng().gameplay;
    // The only draws are the two wonder border tiles.
    for _ in 0..2 {
        rng.below(1);
    }
    sim.execute(A, Command::Unit(UnitOrder::WonderProduction { unit }))
        .unwrap();
    let s = sim.state();
    assert_eq!(s.rng().gameplay, rng);
    let u = s.units().get(unit).unwrap();
    assert!(u.movement.is_zero());
    assert_eq!(u.charges, 1);
    let free = s
        .units()
        .iter()
        .find(|(id, u)| *id != unit && u.kind == UnitKind::Builder)
        .unwrap()
        .1;
    assert_eq!(free.charges, 5);
}

#[test]
fn crouching_tiger_coexists_with_crossbows_and_retains_volley_as_a_field_cannon() {
    let r = stock_rules();
    let tiger = r
        .units
        .iter()
        .find(|d| d.key == "chinese_crouching_tiger")
        .unwrap();
    let successor = r.unit(tiger.upgrade_to.unwrap());
    assert_eq!(successor.key, "field_cannon");
    assert_eq!((tiger.melee, tiger.ranged, tiger.range), (30, 50, 1));
    let (sim, (home, rome, archer, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        qin(w);
        w.player_facts_mut(B).unwrap().leader = Some(Leader::Trajan);
        let home = found(w, A, 2);
        let rome = found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .unique_units
            .insert(tiger.kind.index());
        assert!(economy::can_produce(r, w.state(), home, Item::Unit(tiger.kind)).is_err());
        for actor in [A, B] {
            let p = w.player_facts_mut(actor).unwrap();
            p.techs.insert(TechKind::Machinery.index());
            let p = w.player_mut(actor).unwrap();
            p.set_gold(100000);
        }
        let archer = spawn(w, A, UnitKind::Archer, 1);
        let unit = spawn(w, A, tiger.kind, 3);
        w.edit_unit(unit, |u| {
            u.xp = u.xp_for_next_level();
            u.level = 1;
            u.promotions.insert(PromotionKind::Volley.index());
        });
        (home, rome, archer, unit)
    });
    for city in [home, rome] {
        assert!(
            economy::can_produce(r, sim.state(), city, Item::Unit(UnitKind::Crossbowman)).is_ok()
        );
        assert_eq!(
            economy::can_produce(r, sim.state(), city, Item::Unit(tiger.kind)).is_ok(),
            city == home
        );
    }
    assert_eq!(
        economy::actions::prepare_upgrade(r, sim.state(), A, archer)
            .unwrap()
            .next_kind,
        UnitKind::Crossbowman
    );
    let mut sim = edit(&sim, |w| {
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(successor.prereq_tech.unwrap().index());
    });
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let veteran = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == successor.kind)
        .unwrap()
        .1;
    assert_eq!(veteran.level, 1);
    assert!(veteran.promotions.contains(PromotionKind::Volley.index()));
}
