use super::*;
use c6_rules::SpaceProject;
use c6_state::{
    ProductionItem::{District, Project},
    VictoryKind,
};

fn spaceport(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let (r, ids) = stock_rules();
    let city = found(w, owner, x);
    let rt = SimRuntime::rebuild(w.state());
    for (kind, plot) in [
        (ids.spaceport, plot(x + 1)),
        (ids.industrial_zone, plot(x - 1)),
    ] {
        economy::complete_item(r, w, &rt, city, District { kind, plot });
    }
    city
}

#[test]
fn launches_require_individual_technologies_and_reward_discovery_and_culture() {
    let (r, ids) = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 18);
        spawn(w, B, ids.warrior, 17);
        w.set_terrain(plot(19), Terrain::Tundra, true);
        city
    });
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let before = w.state().players().get(A).unwrap().visible.clone();
    let race = r
        .civics
        .iter()
        .find(|c| c.key == "space_race")
        .unwrap()
        .kind;
    let initial = w.state().players().get(A).unwrap();
    assert!(initial.civic_boosts.contains(race.index()));
    let baseline = initial.lifetime_culture;
    assert_eq!(
        baseline,
        i64::from(
            initial.civic_progress[race.index()]
                + initial.civic_progress[ids.c_state_workforce.index()]
        )
    );
    let rt = sim.runtime();
    let science = economy::city_yields(r, w.state(), city).science;
    assert!(science > 0);
    for (i, (kind, tech)) in [
        (ids.earth_satellite, "rocketry"),
        (ids.moon_landing, "satellites"),
        (ids.mars_colony, "nanotechnology"),
        (ids.exoplanet, "smart_materials"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = Project(kind);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        let required = r.project(kind).prereq_tech.unwrap();
        assert_eq!(r.tech(required).key, tech);
        w.player_mut(A).unwrap().insert_tech(required);
        economy::can_produce(r, w.state(), city, item).unwrap();
        economy::complete_item(r, &mut w, rt, city, item);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.space.space_stage, i as u8 + 1);
        // The launch introduces the only other major under fog.
        assert!(w.state().diplomacy().has_met(A, B));
        assert_eq!(p.ages.era_score, 5 + 4 * (i + 1) as u32);
        assert_eq!(p.discovered.count_ones(), 192);
        assert_eq!(p.visible, before);
        assert_eq!(p.remembered[plot(19).index()].terrain, Terrain::Tundra);
        assert_eq!(p.culture_overflow, if i == 0 { 0 } else { science * 10 });
        assert_eq!(
            p.lifetime_culture, baseline,
            "overflow has not advanced a civic"
        );
    }
    assert!(lifecycle::evaluate_victory(&s).is_none());
    let sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.expedition_speed(), 1);
    assert_eq!(view.iter_visible_foreign_units().count(), 0);
}

#[test]
fn repeatable_stations_consume_aluminum_and_check_power_even_after_port_damage() {
    let (r, ids) = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 18);
        w.add_city_building(city, ids.coal_plant);
        w.player_mut(A)
            .unwrap()
            .insert_tech(r.project(ids.lagrange_laser).prereq_tech.unwrap());
        city
    });
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let speed = |w: &WorldMut<'_>| c6_sim::progression::space::speed(r, w.state(), A);
    let ground = Project(ids.terrestrial_laser);
    let orbital = Project(ids.lagrange_laser);
    assert!(economy::can_produce(r, w.state(), city, ground).is_err());
    w.player_mut(A).unwrap().space_mut().space_stage = 3;
    economy::complete_item(r, &mut w, sim.runtime(), city, Project(ids.exoplanet));
    assert!(economy::can_produce(r, w.state(), city, orbital).is_err());
    w.player_mut(A).unwrap().strategic_stock_mut()[ids.aluminum.index()] = 50;
    economy::can_produce(r, w.state(), city, orbital).unwrap();
    economy::complete_item(r, &mut w, sim.runtime(), city, orbital);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ids.aluminum),
        20
    );
    assert!(economy::can_produce(r, w.state(), city, orbital).is_err());
    for _ in 0..2 {
        economy::can_produce(r, w.state(), city, ground).unwrap();
        economy::complete_item(r, &mut w, sim.runtime(), city, ground);
    }
    assert_eq!(speed(&w), 2);
    w.player_mut(A).unwrap().strategic_stock_mut()[ids.coal.index()] = 3;
    economy::power::settle(r, &mut w, A);
    assert_eq!(speed(&w), 4);
    let d = w.state().board().district(plot(4)).unwrap();
    w.edit_district(d, |d| d.pillaged = true);
    assert!(economy::can_produce(r, w.state(), city, ground).is_err());
    assert_eq!(speed(&w), 4);
    w.edit_district(d, |d| d.pillaged = false);
    economy::power::settle(r, &mut w, A);
    assert_eq!(speed(&w), 2);
}

#[test]
fn science_victory_at_destination_survives_a_checkpoint_and_retains_overshoot() {
    let (sim, _) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            found(w, A, 2);
            let port = spaceport(w, B, 10);
            w.edit_city(port, |c| c.orbital_speed = 3);
            found(w, C, 20);
            let mut p = w.player_mut(B).unwrap();
            p.space_mut().space_stage = 4;
            p.space_mut().expedition_distance = 49;
            p.space_mut().lagrange_lasers = 2;
        },
    );
    let saved = serde_json::to_vec(sim.state()).unwrap();
    for mut host in [
        sim,
        Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
            .with_runtime_verification(true),
    ] {
        assert!(lifecycle::evaluate_victory(host.state()).is_none());
        let report = host.execute(A, Command::EndTurn).unwrap();
        assert!(report.events.contains(&GameEvent::ExpeditionAdvanced {
            player: B,
            distance: SpaceProject::DISTANCE + 2,
            speed: 3
        }));
        let v = host.state().victory().unwrap();
        assert_eq!((v.winner, v.kind), (B, VictoryKind::Science));
    }
}

#[test]
fn world_first_is_per_mission_and_counts_eliminated_rivals() {
    let (r, ids) = stock_rules();
    let (_, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = spaceport(w, A, 3);
        let b = spaceport(w, B, 18);
        w.set_met(A, B); // Isolate project awards from first contact.
        let rt = SimRuntime::rebuild(w.state());
        let score = |w: &WorldMut<'_>, id| w.state().players().get(id).unwrap().ages.era_score;
        economy::complete_item(r, w, &rt, a, Project(ids.earth_satellite));
        economy::complete_item(r, w, &rt, b, Project(ids.earth_satellite));
        assert_eq!((score(w, A), score(w, B)), (4, 2));
        economy::complete_item(r, w, &rt, b, Project(ids.moon_landing));
        w.player_mut(B).unwrap().set_alive(false);
        economy::complete_item(r, w, &rt, a, Project(ids.moon_landing));
        assert_eq!((score(w, A), score(w, B)), (6, 6));
    });
}

#[test]
fn capture_removes_city_launch_effects_but_keeps_project_history_and_other_cities() {
    let (r, i) = stock_rules();
    let (mut sim, (target, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = spaceport(w, A, 2);
        let other = spaceport(w, B, 18);
        let target = spaceport(w, B, 9);
        let rt = SimRuntime::rebuild(w.state());
        for (owner, city) in [(A, home), (B, target)] {
            w.player_mut(owner).unwrap().space_mut().space_stage = 3;
            economy::complete_item(r, w, &rt, city, Project(i.exoplanet));
        }
        let mut p = w.player_mut(B).unwrap();
        p.space_mut().expedition_distance = 24;
        p.strategic_stock_mut()[i.aluminum.index()] = 60;
        p.insert_tech(r.project(i.terrestrial_laser).prereq_tech.unwrap());
        for city in [target, other] {
            economy::complete_item(r, w, &rt, city, Project(i.lagrange_laser));
        }
        economy::complete_item(r, w, &rt, target, Project(i.terrestrial_laser));
        w.edit_city(target, |c| c.hp = 1);
        w.set_war(A, B, true);
        (target, spawn(w, A, i.warrior, 8))
    });
    let speed = |s: &Simulator, p| PlayerView::from_simulator(s, p).unwrap().expedition_speed();
    assert_eq!((speed(&sim, A), speed(&sim, B)), (1, 3));
    attack(&mut sim, attacker, 9);
    let snapshot = bincode::serialize(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(bincode::deserialize(&snapshot).unwrap())
        .with_runtime_verification(true);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city: target,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let city = sim.state().cities().get(target).unwrap();
    assert_eq!(
        (
            city.owner,
            city.orbital_speed,
            city.terrestrial_lasers,
            city.power_demand
        ),
        (A, 0, 0, 0)
    );
    assert_eq!((speed(&sim, A), speed(&sim, B)), (1, 1));
    let p = sim.state().players().get(B).unwrap();
    assert_eq!((p.space.space_stage, p.space.expedition_distance), (4, 24));
    for (kind, expected) in [(i.lagrange_laser, 2), (i.terrestrial_laser, 1)] {
        assert_eq!(p.project_completions(kind), expected);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .player()
                .project_completions(kind),
            0
        );
    }
    economy::can_produce(r, sim.state(), p.capital, Project(i.terrestrial_laser)).unwrap();
}

#[test]
fn moon_landing_multiplies_before_converting_science_to_whole_culture() {
    let (r, i) = stock_rules();
    let (_, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 2);
        found(w, B, 15);
        let before = w.state().players().get(A).unwrap().culture_overflow;
        w.player_mut(A).unwrap().space_mut().space_stage = 1;
        w.player_mut(A).unwrap().set_science_overflow(11000);
        // 26 ticks is just over one tenth of a point.
        w.edit_city(city, |c| {
            c.project_yields_q8[c6_rules::ProjectYield::Science as usize] = 26
        });
        let rate = economy::city_yields(r, w.state(), city).science;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, Project(i.moon_landing));
        assert_eq!(
            w.state().players().get(A).unwrap().culture_overflow - before,
            rate / 10 * 100
        );
    });
}

#[path = "space/duel.rs"]
mod duel;

#[test]
fn fixed_spaceport_price_flat_terrain_and_operating_district_gate() {
    let (r, i) = stock_rules();
    let item = |x| District {
        kind: i.spaceport,
        plot: plot(x),
    };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 19);
        assert!(economy::can_produce(r, w.state(), city, item(4)).is_err());
        w.player_mut(A).unwrap().insert_tech(i.rocketry);
        w.set_terrain(plot(2), Terrain::Grassland, true);
        assert!(economy::can_produce(r, w.state(), city, item(2)).is_err());
        city
    });
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: item(4),
        }),
    )
    .unwrap();
    let site = sim.state().board().district(plot(4)).unwrap();
    assert_eq!(
        sim.state().districts().get(site).unwrap().construction_cost,
        1800
    );
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let project = Project(i.earth_satellite);
    assert!(economy::can_produce(r, w.state(), city, project).is_err());
    assert_eq!(
        economy::credit_production(r, &mut w, sim.runtime(), city, 180000),
        Some(item(4))
    );
    economy::can_produce(r, w.state(), city, project).unwrap();
    w.edit_district(site, |d| d.pillaged = true);
    assert!(economy::can_produce(r, w.state(), city, project).is_err());
}

#[test]
fn internal_rockets_pay_building_grants_each_launch_without_occupying_a_slot() {
    let (r, i) = stock_rules();
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let id = spaceport(w, A, 3);
            found(w, B, 18);
            w.set_met(A, C);
            w.player_mut(C)
                .unwrap()
                .set_city_state(Some(c6_rules::CityState::Ayutthaya));
            w.add_envoys(A, C, 3);
            let title = c6_rules::GovernorPromotion::CitadelOfGod;
            let g = title.governor();
            w.edit_governors(A, |gov, posts| {
                gov.earned[g as usize] = 1 | title.bit() | title.prerequisites();
                posts[g as usize] = id;
                gov.sites.push((g, id, 5));
            });
            w.player_mut(A).unwrap().space_mut().space_stage = 4;
            let rt = SimRuntime::rebuild(w.state());
            let p = w.state().players().get(A).unwrap();
            let before = (
                p.buildings_constructed,
                p.culture_overflow_precise(),
                p.faith_precise(),
            );
            let live = w.state().cities().get(id).unwrap().buildings.count();
            for n in 1..=2 {
                economy::complete_item(r, w, &rt, id, Project(i.terrestrial_laser));
                let p = w.state().players().get(A).unwrap();
                assert_eq!(p.buildings_constructed, before.0 + n);
                assert_eq!(
                    p.culture_overflow_precise() - before.1,
                    i64::from(n) * 25 * 25
                );
                assert_eq!(p.faith_precise() - before.2, i64::from(n) * 64 * 25);
                assert_eq!(w.state().cities().get(id).unwrap().buildings.count(), live);
            }
        },
    );
}

#[test]
fn satellite_shares_new_territory_contacts_but_keeps_old_fog_and_hidden_units() {
    use c6_state::diplomacy::{Deal, Terms};
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 4], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 10);
        found(w, C, 18);
        let fourth = PlayerId::new(3);
        spawn(w, fourth, i.warrior, 22);
        w.set_met(A, B);
        w.add_deal(Deal {
            from: A,
            to: B,
            active: true,
            expires: 30,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Military),
                ..Default::default()
            },
        });
        w.set_alliance_points(A, B, 320);
        // A remembers the old terrain. B surveys this plot for the first time.
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(14).index());
            p.remembered[plot(14).index()].terrain = Terrain::Grassland;
        });
        w.set_terrain(plot(14), Terrain::Tundra, false);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, Project(i.earth_satellite));
        for (who, terrain) in [(A, Terrain::Grassland), (B, Terrain::Tundra)] {
            let p = w.state().players().get(who).unwrap();
            assert!(w.state().diplomacy().has_met(who, C));
            assert!(!w.state().diplomacy().has_met(who, fourth));
            assert_eq!(p.discovered.count_ones(), 192);
            assert!(!p.visible.contains(plot(18).index()));
            assert_eq!(p.remembered[plot(14).index()].terrain, terrain);
        }
        assert!(
            !w.state()
                .players()
                .get(C)
                .unwrap()
                .discovered
                .contains(plot(14).index())
        );
    });
}
