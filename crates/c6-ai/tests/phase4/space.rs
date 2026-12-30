use super::*;
use c6_core::{DistrictKind, ProjectKind, ResourceKind, UnitKind};
use c6_sim::state::{
    ProductionItem::{District, Project},
    VictoryKind,
};

fn spaceport(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let city = found(w, owner, x);
    for (kind, plot) in [
        (DistrictKind::Spaceport, plot(x + 1)),
        (DistrictKind::IndustrialZone, plot(x - 1)),
    ] {
        economy::complete_item(w, city, District { kind, plot });
    }
    city
}

#[test]
fn launches_require_individual_technologies_and_reward_discovery_and_culture() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 18);
        spawn(w, B, UnitKind::Warrior, 17);
        w.set_terrain(plot(19), Terrain::Tundra, true);
        city
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
                + initial.civic_progress[c6_core::CivicKind::StateWorkforce.index()]
        )
    );
    let science = economy::city_yields(r, w.state(), city).science;
    assert!(science > 0);
    for (i, (kind, tech)) in [
        (ProjectKind::EarthSatellite, "rocketry"),
        (ProjectKind::MoonLanding, "satellites"),
        (ProjectKind::MarsColony, "nanotechnology"),
        (ProjectKind::Exoplanet, "smart_materials"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = Project(kind);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        let required = r.project(kind).prereq_tech.unwrap();
        assert_eq!(r.tech(required).key, tech);
        w.edit_player_facts(A, |facts| facts.techs.insert(required.index()));
        economy::can_produce(r, w.state(), city, item).unwrap();
        economy::complete_item(&mut w, city, item);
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
    assert_eq!(
        c6_sim::progression::space::speed(sim.rules(), sim.state(), A),
        1
    );
    assert_eq!(view.iter_visible_foreign_units().count(), 0);
}

#[test]
fn repeatable_stations_consume_aluminum_and_check_power_even_after_port_damage() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 18);
        w.add_city_building(city, c6_core::BuildingKind::CoalPowerPlant);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.project(ProjectKind::LagrangeLaser)
                    .prereq_tech
                    .unwrap()
                    .index(),
            )
        });
        city
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let speed = |w: &WorldMut<'_>| c6_sim::progression::space::speed(r, w.state(), A);
    let ground = Project(ProjectKind::TerrestrialLaser);
    let orbital = Project(ProjectKind::LagrangeLaser);
    assert!(economy::can_produce(r, w.state(), city, ground).is_err());
    w.edit_player(A, |player| player.space.space_stage = 3);
    economy::complete_item(&mut w, city, Project(ProjectKind::Exoplanet));
    assert!(economy::can_produce(r, w.state(), city, orbital).is_err());
    w.edit_player(A, |player| {
        player.strategic_stock[ResourceKind::Aluminum.index()] = 50
    });
    economy::can_produce(r, w.state(), city, orbital).unwrap();
    economy::complete_item(&mut w, city, orbital);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Aluminum),
        20
    );
    assert!(economy::can_produce(r, w.state(), city, orbital).is_err());
    for _ in 0..2 {
        economy::can_produce(r, w.state(), city, ground).unwrap();
        economy::complete_item(&mut w, city, ground);
    }
    assert_eq!(speed(&w), 2);
    w.edit_player(A, |player| {
        player.strategic_stock[ResourceKind::Coal.index()] = 3
    });
    economy::power::settle(&mut w, A);
    assert_eq!(speed(&w), 4);
    let d = w.state().board().district(plot(4)).unwrap();
    w.edit_district(d, |d| d.pillaged = true);
    assert!(economy::can_produce(r, w.state(), city, ground).is_err());
    assert_eq!(speed(&w), 4);
    w.edit_district(d, |d| d.pillaged = false);
    economy::power::settle(&mut w, A);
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
            w.edit_player(B, |p| {
                p.space.space_stage = 4;
                p.space.expedition_distance = 49;
                p.space.lagrange_lasers = 2;
            });
        },
    );
    let saved = serde_json::to_vec(sim.state()).unwrap();
    for mut host in [
        sim,
        Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap()),
    ] {
        assert!(lifecycle::evaluate_victory(host.state()).is_none());
        host.execute(A, Command::EndTurn).unwrap();

        let v = host.state().victory().unwrap();
        assert_eq!((v.winner, v.kind), (B, VictoryKind::Science));
    }
}

#[test]
fn world_first_is_per_mission_and_counts_eliminated_rivals() {
    let (_, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = spaceport(w, A, 3);
        let b = spaceport(w, B, 18);
        w.set_met(A, B); // Isolate project awards from first contact.
        let score = |w: &WorldMut<'_>, id| w.state().players().get(id).unwrap().ages.era_score;
        economy::complete_item(w, a, Project(ProjectKind::EarthSatellite));
        economy::complete_item(w, b, Project(ProjectKind::EarthSatellite));
        assert_eq!((score(w, A), score(w, B)), (4, 2));
        economy::complete_item(w, b, Project(ProjectKind::MoonLanding));
        w.set_alive(B, false);
        economy::complete_item(w, a, Project(ProjectKind::MoonLanding));
        assert_eq!((score(w, A), score(w, B)), (6, 6));
    });
}

#[test]
fn capture_removes_city_launch_effects_but_keeps_project_history_and_other_cities() {
    let r = stock_rules();
    let (mut sim, (target, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = spaceport(w, A, 2);
        let other = spaceport(w, B, 18);
        let target = spaceport(w, B, 9);
        for (owner, city) in [(A, home), (B, target)] {
            w.edit_player(owner, |player| player.space.space_stage = 3);
            economy::complete_item(w, city, Project(ProjectKind::Exoplanet));
        }
        w.edit_player(B, |p| {
            p.space.expedition_distance = 24;
            p.strategic_stock[ResourceKind::Aluminum.index()] = 60;
        });
        w.edit_player_facts(B, |p| {
            p.techs.insert(
                r.project(ProjectKind::TerrestrialLaser)
                    .prereq_tech
                    .unwrap()
                    .index(),
            );
        });
        for city in [target, other] {
            economy::complete_item(w, city, Project(ProjectKind::LagrangeLaser));
        }
        economy::complete_item(w, target, Project(ProjectKind::TerrestrialLaser));
        w.edit_city(target, |c| c.hp = 1);
        w.set_war(A, B, true);
        (target, spawn(w, A, UnitKind::Warrior, 8))
    });
    let speed = |s: &Simulator, p| c6_sim::progression::space::speed(s.rules(), s.state(), p);
    assert_eq!((speed(&sim, A), speed(&sim, B)), (1, 3));
    attack(&mut sim, attacker, 9);
    let snapshot = bincode::serialize(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(bincode::deserialize(&snapshot).unwrap());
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
    for (kind, expected) in [
        (ProjectKind::LagrangeLaser, 2),
        (ProjectKind::TerrestrialLaser, 1),
    ] {
        assert_eq!(p.project_completions(kind), expected);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .player()
                .project_completions(kind),
            0
        );
    }
    economy::can_produce(
        r,
        sim.state(),
        p.capital,
        Project(ProjectKind::TerrestrialLaser),
    )
    .unwrap();
}

#[test]
fn moon_landing_multiplies_before_converting_science_to_whole_culture() {
    let r = stock_rules();
    let (_, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = spaceport(w, A, 2);
        found(w, B, 15);
        let before = w.state().players().get(A).unwrap().culture_overflow;
        w.edit_player(A, |player| player.space.space_stage = 1);
        w.edit_player(A, |player| player.set_science_overflow(11000));
        // 26 ticks is just over one tenth of a point.
        w.edit_city(city, |c| {
            c.project_yields_q8[c6_rules::ProjectYield::Science as usize] = 26
        });
        let rate = economy::city_yields(r, w.state(), city).science;
        economy::complete_item(w, city, Project(ProjectKind::MoonLanding));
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
    let r = stock_rules();
    let item = |x| District {
        kind: DistrictKind::Spaceport,
        plot: plot(x),
    };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 19);
        assert!(economy::can_produce(r, w.state(), city, item(4)).is_err());
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(c6_core::TechKind::Rocketry.index())
        });
        w.set_terrain(plot(2), Terrain::Grassland, true);
        assert!(economy::can_produce(r, w.state(), city, item(2)).is_err());
        city
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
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
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let project = Project(ProjectKind::EarthSatellite);
    assert!(economy::can_produce(r, w.state(), city, project).is_err());
    assert_eq!(
        economy::credit_production(&mut w, city, 180000),
        Some(item(4))
    );
    economy::can_produce(r, w.state(), city, project).unwrap();
    w.edit_district(site, |d| d.pillaged = true);
    assert!(economy::can_produce(r, w.state(), city, project).is_err());
}

#[test]
fn internal_rockets_pay_building_grants_each_launch_without_occupying_a_slot() {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let id = spaceport(w, A, 3);
            found(w, B, 18);
            w.set_met(A, C);
            w.edit_player(C, |player| {
                player.city_state = Some(c6_rules::CityState::Ayutthaya)
            });
            w.add_envoys(A, C, 3);
            let title = c6_rules::GovernorPromotion::CitadelOfGod;
            let g = title.governor();
            w.edit_governors(A, |gov, posts| {
                gov.earned[g as usize] = 1 | title.bit() | title.prerequisites();
                posts[g as usize] = id;
                gov.sites.push((g, id, 5));
            });
            w.edit_player(A, |player| player.space.space_stage = 4);
            let p = w.state().players().get(A).unwrap();
            let before = (
                p.buildings_constructed,
                p.culture_overflow_precise(),
                p.faith_precise(),
            );
            let live = w.state().cities().get(id).unwrap().buildings.count();
            for n in 1..=2 {
                economy::complete_item(w, id, Project(ProjectKind::TerrestrialLaser));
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
    use c6_sim::state::diplomacy::{Deal, Terms};
    scenario(&[PlayerKind::Major; 4], |w| {
        let city = spaceport(w, A, 3);
        found(w, B, 10);
        found(w, C, 18);
        let fourth = PlayerId::new(3);
        spawn(w, fourth, UnitKind::Warrior, 22);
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
        economy::complete_item(w, city, Project(ProjectKind::EarthSatellite));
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
