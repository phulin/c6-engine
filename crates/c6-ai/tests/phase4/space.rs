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
        assert_eq!(p.ages.era_score, 4 * (i + 1) as u32);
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
fn repeatable_stations_consume_aluminum_and_depend_on_live_power_and_spaceport() {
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
    w.player_mut(A).unwrap().space_mut().space_stage = 4;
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
    assert_eq!(speed(&w), 2);
    w.edit_district(d, |d| d.pillaged = false);
    economy::power::settle(r, &mut w, A);
    assert_eq!(speed(&w), 2);
}

#[test]
fn science_victory_at_destination_survives_a_checkpoint_and_caps_overshoot() {
    let (sim, _) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            found(w, A, 2);
            spaceport(w, B, 10);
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
            distance: SpaceProject::DISTANCE,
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
