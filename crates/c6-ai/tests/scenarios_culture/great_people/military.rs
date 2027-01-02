use super::actions::{activate, setup};
use super::*;
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Channel, DistrictRole as Role, MilitaryFormation as Rank, TargetKind, WorkKind};
use c6_sim::{CityOrder, MovementOrder, ProgressionOrder, UnitOrder};
use c6_sim::{
    combat,
    diplomacy::loyalty,
    modifiers::{self, Evaluation},
    movement,
    progression::{self, works},
};

fn kind(name: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == name)
        .unwrap()
        .kind
}

fn recruit(
    name: &str,
    extra: impl FnOnce(&mut WorldMut<'_>, CityId),
) -> (Simulator, CityId, UnitId) {
    let sea = individuals().find(|(_, d)| d.key == name).unwrap().1.class == G::Admiral;
    setup(name, sea.then_some(Role::Harbor), |w, c| {
        if sea {
            w.set_terrain(plot(3), Terrain::Coast, false);
        }
        extra(w, c)
    })
}

fn strength(sim: &Simulator, id: UnitId) -> i32 {
    let u = sim.state().units().get(id).unwrap();
    combat::evaluate_unit_strength(
        sim.state(),
        id,
        true,
        AttackMode::Melee,
        None,
        u.plot,
        plot(4),
    )
}

fn bonus(sim: &Simulator, id: UnitId, ch: Channel) -> i32 {
    modifiers::unit_bonus(sim.state(), sim.state().units().get(id).unwrap(), ch)
}

fn production(sim: &Simulator, city: CityId, k: UnitKind) -> i32 {
    let mut ctx = Evaluation::for_city(sim.state(), city);
    ctx.target = Some(k);
    ctx.sum_i32(TargetKind::City, Channel::UnitProductionPercent)
}

#[test]
fn military_people_have_one_charge_or_one_work_except_dandara() {
    let mut total = 0;
    for (id, d) in individuals().filter(|(_, d)| matches!(d.class, G::Admiral | G::General)) {
        total += 1;
        assert_eq!(
            id.works().len() + usize::from(d.action_charges),
            if d.key == "dandara" { 2 } else { 1 }
        );
        assert_eq!(d.action().is_some(), id.works().is_empty(), "{}", d.key);
    }
    assert_eq!(total, 47);
}

#[test]
fn sun_tzu_commands_two_eras_until_publishing_his_writing() {
    let (mut sim, c, g) = setup("sun_tzu", Some(Role::Center), |w, _| {
        spawn(w, A, UnitKind::Warrior, 1);
        spawn(w, A, UnitKind::Swordsman, 2);
        spawn(w, A, UnitKind::Musketman, 3);
        spawn(w, A, UnitKind::Knight, 4);
        spawn(w, A, UnitKind::Swordsman, 5);
    });
    assert_eq!(sim.state().units().get(g).unwrap().charges, 0);
    let activate = Command::Unit(UnitOrder::ActivateGreatPerson { unit: g });
    sim.validate(A, &activate).unwrap();
    let troops = sim.state().players().get(A).unwrap().units[..5].to_vec();
    let before: Vec<_> = troops
        .iter()
        .map(|&id| (strength(&sim, id), movement::max_movement(sim.state(), id)))
        .collect();
    let expected = works::creation(sim.state(), A, g).unwrap();
    sim.execute(A, activate).unwrap();
    assert_eq!(sim.state().cities().get(c).unwrap().works, [expected]);
    assert!(sim.state().units().get(g).is_none());
    assert_eq!(
        sim.state().cities().get(c).unwrap().works[0].kind,
        WorkKind::Writing
    );
    for ((id, (cs, mp)), led) in troops.into_iter().zip(before).zip([0, 1, 0, 1, 0]) {
        assert_eq!(cs - strength(&sim, id), 5 * led);
        assert_eq!(
            mp,
            movement::max_movement(sim.state(), id) + MovementPoints::from_whole(led as u32)
        );
    }
}

#[test]
fn promotion_requires_matching_domain_and_persists_training_on_one_unit() {
    for (name, k, percent) in [
        ("artemisia", UnitKind::Galley, 0),
        ("hannibal_barca", UnitKind::Warrior, 0),
        ("himerios", UnitKind::Galley, 25),
        ("timur", UnitKind::Warrior, 25),
        ("john_monash", UnitKind::Warrior, 75),
        ("vijaya_wimalaratne", UnitKind::Warrior, 100),
        ("laskarina_bouboulina", UnitKind::Galley, 50),
        ("sergey_gorshkov", UnitKind::Galley, 100),
        ("clancy_fernando", UnitKind::Galley, 200),
    ] {
        let (mut sim, _, gp) = recruit(name, |w, _| {
            spawn(
                w,
                A,
                if k == UnitKind::Galley {
                    UnitKind::Warrior
                } else {
                    UnitKind::Galley
                },
                3,
            );
        });
        assert!(
            sim.validate(
                A,
                &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
            )
            .is_err()
        );
        let mut s = sim.snapshot();
        let id = spawn(&mut s.world_mut(&mut c6_sim::SimRuntime::setup()), A, k, 3);
        let mut locked = s.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = locked.world_mut(&mut context);
        world.set_unit_xp(id, world.unit(id).xp_for_next_level());
        assert!(
            Simulator::from_snapshot(locked)
                .validate(
                    A,
                    &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
                )
                .is_err()
        );
        sim = Simulator::from_snapshot(s);
        activate(&mut sim, gp);
        sim = restore(&sim, A);
        assert!(sim.state().units().get(id).unwrap().can_promote());
        assert_eq!(bonus(&sim, id, Channel::ExperiencePercent), percent);
        assert_eq!(
            bonus(
                &sim,
                sim.state().players().get(A).unwrap().units[0],
                Channel::ExperiencePercent
            ),
            0
        );
    }
}

#[test]
fn formation_retirements_require_a_single_and_bypass_civic_gates() {
    for (name, k, rank) in [
        ("gaius_duilius", UnitKind::Galley, Rank::Corps),
        ("el_cid", UnitKind::Warrior, Rank::Corps),
        ("santa_cruz", UnitKind::Galley, Rank::Army),
        ("napoleon_bonaparte", UnitKind::Warrior, Rank::Army),
    ] {
        let (mut sim, _, gp) = recruit(name, |w, _| {
            spawn(w, A, k, 3);
        });
        let id = sim.state().players().get(A).unwrap().units[0];
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_formation(id, Rank::Corps);
        assert!(
            Simulator::from_snapshot(s)
                .validate(
                    A,
                    &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
                )
                .is_err()
        );
        let start = sim.state().players().get(A).unwrap().ages.era_score;
        activate(&mut sim, gp);
        assert_eq!(
            sim.state().players().get(A).unwrap().ages.era_score,
            start + 2
        );
        assert_eq!(sim.state().units().get(id).unwrap().formation, rank);
        let item = sim.state().unit_moments(A).last().unwrap();
        assert_eq!(
            item.key,
            c6_sim::state::MomentKey::Formation {
                naval: k == UnitKind::Galley,
                rank
            }
        );
        assert_eq!((item.unit, item.era_score, item.player_era), (k, 2, None));
        assert!(item.world_first);
    }
}

#[test]
fn reinforcements_use_local_unique_overrides_promotion_thresholds_and_resource_grants() {
    let r = stock_rules();
    for (name, unit, res) in [
        ("themistocles", "quadrireme", None),
        ("francis_drake", "english_seadog", None),
        ("yi_sun_sin", "ironclad", Some(ResourceKind::Coal)),
        (
            "franz_von_hipper",
            "brazilian_minas_geraes",
            Some(ResourceKind::Coal),
        ),
        ("chester_nimitz", "german_uboat", Some(ResourceKind::Oil)),
        ("gustavus_adolphus", "bombard", None),
        ("rani_lakshmibai", "russian_cossack", None),
        ("samori_ture", "spec_ops", None),
        ("douglas_macarthur", "tank", Some(ResourceKind::Oil)),
        ("ahmad_shah_massoud", "modern_at", None),
    ] {
        let k = kind(unit);
        let (mut sim, c, gp) = recruit(name, |w, _| {
            if r.unit(k).flags.unique {
                w.grant_unique_unit_index(A, k.index());
            }
        });
        let mut s = sim.snapshot();
        spawn(&mut s.world_mut(&mut c6_sim::SimRuntime::setup()), B, k, 3);
        assert!(
            Simulator::from_snapshot(s)
                .validate(
                    A,
                    &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
                )
                .is_err()
        );
        activate(&mut sim, gp);
        let p = sim.state().players().get(A).unwrap();
        let u = sim.state().units().get(p.units[0]).unwrap();
        assert_eq!(u.kind, k, "{name}");
        assert_eq!(u.plot, plot(3));
        assert_eq!(u.can_promote(), unit != "quadrireme");
        assert_eq!(p.unit_counts[k.index()], 1);
        if matches!(name, "themistocles" | "chester_nimitz") {
            assert_eq!(production(&sim, c, k), 20);
        }
        if name == "francis_drake" {
            assert_eq!(bonus(&sim, u.id, Channel::PlunderYieldPercent), 50);
        }
        if let Some(res) = res {
            let mut s = sim.snapshot();
            economy::collect_strategic_resources(
                &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
                A,
            );
            assert_eq!(s.players().get(A).unwrap().strategic_stock[res.index()], 1);
        }
    }
}

#[test]
fn boudica_replaces_adjacent_barbarians_preserving_damage_experience_and_formation() {
    let (sim, _, gp) = recruit("boudica", |_, _| {});
    assert!(
        sim.validate(
            A,
            &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
        )
        .is_err()
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    add_raiders(&mut w);
    let old = spawn(&mut w, C, UnitKind::Warrior, 4);
    w.set_unit_hp(old, 37);
    w.set_unit_xp(old, 8);
    w.set_unit_formation(old, Rank::Corps);
    let near = spawn(&mut w, C, UnitKind::Builder, 4);
    w.set_unit_charges(near, 1);
    w.record_capture(near, B);
    let far = spawn(&mut w, C, UnitKind::Slinger, 5);
    let other = spawn(&mut w, B, UnitKind::Warrior, 2);
    // Publish the staged arrivals before taking the pre-activation snapshot.
    c6_sim::visibility::refresh_all(&mut w);
    assert!(w.state().diplomacy().has_met(A, B));
    let mut sim = Simulator::from_snapshot(s);
    activate(&mut sim, gp);
    let s = sim.state();
    assert!(s.units().get(old).is_none() && s.units().get(near).is_none());
    assert_eq!(s.units().get(far).unwrap().owner, C);
    assert_eq!(s.units().get(other).unwrap().owner, B);
    let troops = &s.players().get(A).unwrap().units;
    assert_eq!(troops.len(), 2);
    let builder = troops
        .iter()
        .find_map(|&id| s.units().get(id).filter(|u| u.kind == UnitKind::Builder))
        .unwrap();
    assert_eq!(builder.charges, 1);
    assert_eq!(s.captured_from(builder.id), Some(B));
    let u = troops
        .iter()
        .filter_map(|&id| s.units().get(id))
        .find(|u| u.kind == UnitKind::Warrior)
        .unwrap();
    assert_eq!(
        (u.hp, u.xp, u.formation, u.plot),
        (37, 8, Rank::Corps, plot(4))
    );
    assert!(u.acted_this_turn && u.movement.is_zero());
}
#[test]
fn local_loyalty_harbor_trade_and_air_capacity_apply_only_at_the_host() {
    use c6_sim::state::air::Base;
    for (name, amount) in [
        ("aethelflaed", 2),
        ("simon_bolivar", 4),
        ("sudirman", 6),
        ("togo_heihachiro", 6),
    ] {
        let (mut sim, c, gp) = if name == "togo_heihachiro" {
            recruit(name, |_, _| {})
        } else {
            setup(name, Some(Role::Center), |_, _| {})
        };
        let delta = |sim: &Simulator| loyalty::loyalty_per_turn_q8(sim.state(), c);
        let before = delta(&sim);
        activate(&mut sim, gp);
        assert_eq!(delta(&sim) - before, amount * 256);
    }
    let (mut sim, c, gp) = recruit("zheng_he", |_, _| {});
    let cap = sim.state().players().get(A).unwrap().trade_capacity;
    activate(&mut sim, gp);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.trade_capacity, cap + 1);
    assert_eq!(
        sim.state().units().get(p.units[0]).unwrap().kind,
        UnitKind::Trader
    );
    assert_eq!(
        sim.state().cities().get(c).unwrap().incoming_trade_bonuses,
        1
    );
    let (mut sim, host, gp) = setup("marina_raskova", Some(Role::Aerodrome), |w, _| {
        let base = Base::Aerodrome(w.state().board().district(plot(3)).unwrap());
        // This field has neither a Hangar nor an Airport.
        for _ in 0..2 {
            let id = spawn(w, A, kind("fighter"), 3);
            w.base_aircraft(id, base);
        }
    });
    let base = Base::Aerodrome(sim.state().board().district(plot(3)).unwrap());
    assert_eq!(
        combat::air::aerodrome_capacity(sim.state(), host),
        Some((2, 2))
    );
    assert!(combat::air::available_base(sim.state(), A, base).is_none());
    activate(&mut sim, gp);
    let restored = restore(&sim, A);
    assert_eq!(
        combat::air::aerodrome_capacity(restored.state(), host),
        Some((2, 3))
    );
    assert_eq!(
        combat::air::available_base(restored.state(), A, base),
        Some(plot(3))
    );
}

#[test]
fn joan_requires_a_relic_venue_and_nzinga_awards_an_envoy() {
    let (sim, _, gp) = recruit("joan_of_arc", |w, c| {
        w.remove_city_building(c, BuildingKind::Palace)
    });
    assert!(
        sim.validate(
            A,
            &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
        )
        .is_err()
    );
    let (mut sim, c, gp) = recruit("joan_of_arc", |_, _| {});
    activate(&mut sim, gp);
    assert_eq!(
        sim.state().cities().get(c).unwrap().works[0].kind,
        WorkKind::Relic
    );
    let (mut sim, _, gp) = recruit("ana_nzinga", |_, _| {});
    let n = sim.state().players().get(A).unwrap().envoys_available;
    activate(&mut sim, gp);
    assert_eq!(
        sim.state().players().get(A).unwrap().envoys_available,
        n + 1
    );
}

#[test]
fn hopper_selects_two_distinct_researchable_technologies_before_awarding_either() {
    let r = stock_rules();
    let (mut sim, _, gp) = recruit("grace_hopper", |_, _| {});
    let mut copy = restore(&sim, A);
    let before = sim.snapshot();
    activate(&mut sim, gp);
    activate(&mut copy, gp);
    let gained = sim.state().players().get(A).unwrap().techs;
    assert_eq!(gained, copy.state().players().get(A).unwrap().techs);
    assert_eq!(gained.count(), 2);
    for t in &r.techs {
        if gained.contains(t.kind.index()) {
            assert!(progression::can_research_tech(&before, A, t.kind));
        }
    }
}

#[test]
fn magellan_requires_water_and_copies_the_visible_luxury() {
    let (mut sim, _, gp) = recruit("ferdinand_magellan", |w, _| {
        w.set_resource(plot(3), ResourceKind::Wine);
        w.set_resource(plot(2), ResourceKind::Wine);
    });
    let mut land = sim.snapshot();
    land.world_mut(&mut c6_sim::SimRuntime::setup())
        .move_unit(gp, plot(2));
    assert!(
        Simulator::from_snapshot(land)
            .validate(
                A,
                &Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp })
            )
            .is_err()
    );
    let before = sim.state().players().get(A).unwrap().gold;
    activate(&mut sim, gp);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, before + 30000);
    assert_eq!(p.free_luxuries, vec![(ResourceKind::Wine, 1)]);
}

#[test]
fn naval_and_land_legacies_apply_to_their_respective_units() {
    let r = stock_rules();
    for (name, sea) in [("horatio_nelson", true), ("georgy_zhukov", false)] {
        let (mut sim, c, gp) = recruit(name, |w, _| {
            w.grant_civic(A, r.flanking_civic.unwrap());
            let k = if sea {
                UnitKind::Galley
            } else {
                UnitKind::Warrior
            };
            spawn(w, A, k, 3);
            spawn(w, A, k, 5);
        });
        let id = sim.state().players().get(A).unwrap().units[0];
        let before = strength(&sim, id);
        activate(&mut sim, gp);
        assert_eq!(strength(&sim, id), before + 1);
        if sea {
            let c = sim.state().cities().get(c).unwrap();
            assert!(
                c.has_building(BuildingKind::Lighthouse) && c.has_building(BuildingKind::Shipyard)
            );
        }
    }
    let (mut sim, c, gp) = recruit("dwight_eisenhower", |_, _| {});
    activate(&mut sim, gp);
    let mut state = sim.snapshot();
    let later = found(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()), A, 8);
    let sim = Simulator::from_snapshot(state);
    assert_eq!(production(&sim, later, UnitKind::Warrior), 0);
    assert_eq!(production(&sim, c, UnitKind::Warrior), 5);
    assert_eq!(production(&sim, c, UnitKind::Builder), 0);
    let (mut sim, _, gp) = recruit("rajendra_chola", |w, _| {
        spawn(w, A, UnitKind::Galley, 3);
    });
    let id = sim.state().players().get(A).unwrap().units[0];
    let before = strength(&sim, id);
    activate(&mut sim, gp);
    assert_eq!(strength(&sim, id), before + 3);
    let (mut sim, _, gp) = recruit("ching_shih", |w, _| {
        spawn(w, A, UnitKind::Galley, 3);
    });
    let before = sim.state().players().get(A).unwrap().gold;
    activate(&mut sim, gp);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, before + 50000);
    assert_eq!(bonus(&sim, p.units[0], Channel::PlunderYieldPercent), 60);
    let (mut sim, _, gp) = recruit("joaquim_marques_lisboa", |_, _| {});
    activate(&mut sim, gp);
    for home in [false, true] {
        let mut ctx = Evaluation::for_player(sim.state(), A);
        ctx.friendly = Some(home);
        assert_eq!(
            ctx.sum_i32(TargetKind::Player, Channel::WearinessPercent),
            -25
        );
    }
}

#[test]
fn erikson_opens_ocean_and_recomputes_existing_naval_sight() {
    let (mut sim, _, gp) = recruit("leif_erikson", |w, _| {
        for x in 4..=10 {
            w.set_terrain(plot(x), Terrain::Ocean, false);
        }
        w.set_terrain(plot(7), Terrain::Coast, false);
        spawn(w, A, UnitKind::Galley, 7);
    });
    let id = sim.state().players().get(A).unwrap().units[0];
    let can_sail = |sim: &Simulator| {
        movement::evaluate_step(sim.state(), id, plot(7), plot(8), false, false).is_ok()
    };
    assert!(!can_sail(&sim));
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(10).index())
    );
    activate(&mut sim, gp);
    assert!(can_sail(&sim));
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(10).index())
    );
}

#[test]
fn route_search_refills_when_entering_and_leaving_commander_range() {
    for (x, dest, expected) in [(7, 2, true), (5, 10, false)] {
        let (sim, _, _) = recruit("hannibal_barca", |w, _| {
            spawn(w, A, UnitKind::Swordsman, x);
        });
        let id = sim.state().players().get(A).unwrap().units[0];
        let mut rt = SimRuntime::rebuild(sim.state());
        let reach =
            movement::tactical_reach(sim.state(), &mut rt, id, movement::NavView::Actual, 2);
        assert_eq!(reach.iter().any(|a| a.plot == plot(dest)), expected);
    }
}

#[test]
fn clancy_fernando_grants_strength_without_movement() {
    let (sim, _, admiral) = recruit("clancy_fernando", |w, _| {
        w.set_terrain(plot(5), Terrain::Coast, false);
        spawn(w, A, UnitKind::MissileCruiser, 5);
    });
    let ship = sim.state().players().get(A).unwrap().units[0];
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(admiral);
    let alone = Simulator::from_snapshot(state);
    assert_eq!(strength(&sim, ship) - strength(&alone, ship), 5);
    assert_eq!(
        movement::max_movement(sim.state(), ship),
        movement::max_movement(alone.state(), ship)
    );
}

#[test]
fn admiral_bonuses_do_not_stack_or_reach_land_units() {
    let (sim, _, gp) = recruit("artemisia", |w, _| {
        w.set_terrain(plot(4), Terrain::Coast, false);
        spawn(w, A, kind("quadrireme"), 4);
        spawn(w, A, UnitKind::Swordsman, 5);
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let admiral = w.state().units().get(gp).unwrap().kind;
    let other = spawn(&mut w, A, admiral, 4);
    let person = individuals()
        .find(|(_, d)| d.key == "gaius_duilius")
        .unwrap()
        .0;
    w.record_great_person_past(c6_sim::state::great_people::Past {
        cost: 0,
        person,
        turn: 1,
        recipient: Some((A, other)),
    });
    let both = Simulator::from_snapshot(s);
    let ship = sim.state().players().get(A).unwrap().units[0];
    let land = sim.state().players().get(A).unwrap().units[1];
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(gp);
    let none = Simulator::from_snapshot(s);
    for stage in [&sim, &both] {
        assert_eq!(strength(stage, ship) - strength(&none, ship), 5);
        assert_eq!(strength(stage, land), strength(&none, land));
        assert_eq!(
            movement::max_movement(stage.state(), ship),
            movement::max_movement(none.state(), ship) + MovementPoints::ONE
        );
    }
}

#[test]
fn general_commands_the_embarked_knight_but_never_the_jong_in_the_same_escort() {
    let (mut sim, _, _) = recruit("sun_tzu", |w, _| {
        for x in 4..=10 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.grant_tech(A, TechKind::Shipbuilding);
        spawn(w, A, kind("indonesian_jong"), 4);
        let knight = spawn(w, A, UnitKind::Knight, 4);
        w.set_unit_embarked(knight, true);
    });
    let troops = sim.state().players().get(A).unwrap().units[..2].to_vec();
    let (guard, charge) = (troops[0], troops[1]);
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    for id in [guard, charge] {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_movement(id, MovementPoints::ZERO);
    }
    let mut sim = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    );
    for id in [guard, charge] {
        assert_eq!(
            movement::max_movement(sim.state(), id),
            MovementPoints::from_whole(5)
        );
        let mut rt = SimRuntime::rebuild(sim.state());
        let route = movement::route(
            sim.state(),
            &mut rt,
            id,
            plot(5),
            movement::NavView::Actual,
            1000,
        )
        .unwrap();
        assert_eq!(route[0].remaining, MovementPoints::from_whole(4));
    }
    for actor in [A, B] {
        let city = sim.state().players().get(actor).unwrap().capital;
        for command in [
            Command::Progression(ProgressionOrder::ChooseTech {
                tech: TechKind::Mining,
            }),
            Command::Progression(ProgressionOrder::ChooseCivic {
                civic: c6_core::CivicKind::CodeOfLaws,
            }),
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item: ProductionItem::Unit(UnitKind::Warrior),
            }),
            Command::EndTurn,
        ] {
            sim.execute(actor, command).unwrap();
        }
    }
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(5),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(guard).unwrap().movement,
        MovementPoints::from_whole(4)
    );
    assert_eq!(
        sim.state().units().get(charge).unwrap().movement,
        MovementPoints::from_whole(2)
    );
}

#[test]
fn nihang_uses_current_owner_era_for_commanders() {
    let (sim, _, _) = recruit("hannibal_barca", |w, _| {
        spawn(w, A, kind("lahore_nihang"), 3);
    });
    let id = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == kind("lahore_nihang"))
        .unwrap()
        .0;
    for (era, led) in [
        (Era::Ancient, 0),
        (Era::Classical, 1),
        (Era::Medieval, 1),
        (Era::Renaissance, 0),
    ] {
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_era(A, era);
        let sim = Simulator::from_snapshot(s);
        assert_eq!(strength(&sim, id), 25 + 5 * led);
        assert_eq!(
            movement::max_movement(sim.state(), id),
            MovementPoints::from_whole(2 + led as u32)
        );
    }
}

fn add_raiders(w: &mut WorldMut<'_>) {
    w.add_player(
        "Raiders".into(),
        PlayerKind::Barbarian,
        c6_core::GovernmentKind::Chiefdom,
    );
}

#[test]
fn converted_horse_archer_gets_the_generals_promotion_but_no_training_ability() {
    let horse = kind("barbarian_horse_archer");
    let (mut sim, _, gp) = recruit("boudica", |w, _| {
        add_raiders(w);
        spawn(w, C, horse, 4);
    });
    activate(&mut sim, gp);
    let archer = sim.state().players().get(A).unwrap().units[0];
    assert_eq!(sim.state().units().get(archer).unwrap().kind, horse);
    assert_eq!(sim.state().captured_from(archer), Some(C));
    for key in ["timur", "john_monash", "vijaya_wimalaratne"] {
        let person = individuals().find(|(_, d)| d.key == key).unwrap().0;
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_great_person_individual(G::General, person);
        let cost = w.state().great_people().offer(G::General).unwrap().cost;
        w.change_person_points(A, G::General, cost * 100);
        let mut branch = Simulator::from_snapshot(s);
        perform(&mut branch, A, Recruit(person));
        let mut s = branch.snapshot();
        let general = *s.players().get(A).unwrap().units.last().unwrap();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(general, plot(4));
        let mut branch = Simulator::from_snapshot(s);
        activate(&mut branch, general);
        assert!(branch.state().units().get(archer).unwrap().can_promote());
        assert_eq!(bonus(&branch, archer, Channel::ExperiencePercent), 0);
    }
}

#[test]
fn bolivar_draws_distinct_commanders_without_replacing_regular_offers() {
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::SimonBolivar));
        found(w, A, 2);
        found(w, B, 15);
        c6_sim::progression::great_people::initialize(w);
        let offers = w.state().great_people().current;
        let mut drawn = Vec::new();
        for era in [
            Era::Classical,
            Era::Medieval,
            Era::Renaissance,
            Era::Industrial,
            Era::Modern,
            Era::Atomic,
            Era::Information,
            Era::Future,
        ] {
            progression::ages::advance(w, era);
            let past = w.state().great_people().past.last().unwrap();
            assert_eq!(past.person.definition().unwrap().class, G::Comandante);
            let (owner, unit) = past.recipient.unwrap();
            assert_eq!(owner, A);
            assert_eq!(
                w.state().units().get(unit).unwrap().kind,
                UnitKind::ComandanteGeneral
            );
            assert!(!drawn.contains(&past.person));
            drawn.push(past.person);
            assert_eq!(w.state().great_people().current, offers);
        }
    });
}

#[test]
fn paez_heals_llaneros_and_leaves_an_independent_cavalry_bonus() {
    let (mut sim, (leader, cavalry, warrior)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::SimonBolivar));
        found(w, A, 2);
        found(w, B, 15);
        let leader = spawn(w, A, UnitKind::ComandanteGeneral, 2);
        w.set_unit_charges(leader, 1);
        let person = individuals()
            .find(|(_, d)| d.key == "commandante_antonio_paez")
            .unwrap()
            .0;
        w.record_great_person_past(c6_sim::state::great_people::Past {
            person,
            cost: 0,
            turn: 1,
            recipient: Some((A, leader)),
        });
        let cavalry = spawn(w, A, UnitKind::ColombianLlanero, 3);
        w.set_unit_hp(cavalry, 50);
        (leader, cavalry, spawn(w, A, UnitKind::Warrior, 1))
    });
    let before = strength(&sim, warrior);
    let moves = movement::max_movement(sim.state(), warrior);
    activate(&mut sim, leader);
    assert_eq!(before - strength(&sim, warrior), 5);
    assert_eq!(moves, movement::max_movement(sim.state(), warrior));
    assert_eq!(sim.state().units().get(cavalry).unwrap().hp, 100);
    assert!(
        sim.state()
            .unit_grants(cavalry)
            .training
            .has(c6_rules::training::Training::Paez)
    );
}

#[test]
fn recaptured_city_loses_its_admirals_shipbuilding_bonus() {
    for (name, ship) in [
        ("themistocles", UnitKind::MissileCruiser),
        ("chester_nimitz", UnitKind::Submarine),
    ] {
        let (mut sim, capital, gp) = recruit(name, |_, _| {});
        activate(&mut sim, gp);
        let mut state = sim.snapshot();
        let mut runtime = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut runtime);
        let city = found(&mut w, A, 9);
        let mut ctx = Evaluation::for_city(w.state(), city);
        ctx.target = Some(ship);
        assert_eq!(
            ctx.sum_i32(TargetKind::City, Channel::UnitProductionPercent),
            20
        );
        w.transfer_city(city, B);
        w.transfer_city(city, A);
        let sim = Simulator::from_snapshot(state);
        assert_eq!(production(&sim, capital, ship), 20);
        assert_eq!(production(&sim, city, ship), 0);
    }
}
