use super::*;

fn frontier(hp: i16) -> (Simulator, UnitId) {
    scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        let (_, scout) = camp(w, 5, 9);
        w.edit_unit(scout, |u| u.hp = hp);
        w.set_terrain(plot(8), Terrain::Grassland, true);
        scout
    })
}

#[test]
fn exploration_forecast_and_choice_do_not_consult_unknown_elevations() {
    let (sim, scout) = frontier(100);
    let mut hidden = sim.snapshot();
    hidden
        .world_mut(&mut DeltaLog::new())
        .set_terrain(plot(12), Terrain::Mountain, false);
    let forecast = |sim: &Simulator| {
        let v = PlayerView::from_simulator(sim, C).unwrap();
        assert!(!v.is_discovered(plot(12)));
        v.projected_sight(scout, plot(12), |_| panic!("unexplored origin"));
        let mut plots = vec![];
        v.projected_sight(scout, plot(11), |p| {
            assert!(!plots.contains(&p));
            plots.push(p)
        });
        assert!(plots.contains(&plot(13)));
        let mut rng = Rng::from_seed(42);
        let cmd = NpcDriver::new().choose_command(&v, &mut rng);
        assert_eq!(rng, Rng::from_seed(42));
        assert!(matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout));
        (plots, cmd)
    };
    assert_eq!(forecast(&sim), forecast(&resume(hidden)));
}

#[test]
fn injured_scout_at_half_health_finishes_the_same_batches_after_restore() {
    let (mut sim, scout) = frontier(50);
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        ai.state().seats[C.index()].activation.phase(),
        c6_ai::npc::ActivationPhase::Exploration
    );
    let json = serde_json::to_value(ai.state()).unwrap();
    let pass = &json["seats"][C.index()]["activation"]["progress"]["Movement"]["exploration"];
    assert_eq!(pass["pass"], 1);
    assert!(pass["forbidden"].as_array().unwrap().len() >= 2);
    let mut copy = resume(sim.snapshot());
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    for _ in 0..6 {
        let next = choose(&sim, &mut ai);
        assert_eq!(next, choose(&copy, &mut restored));
        assert_eq!(ai.state(), restored.state());
        if next == Command::EndTurn {
            break;
        }
        sim.execute(C, next.clone()).unwrap();
        copy.execute(C, next).unwrap();
    }
    assert_eq!(choose(&sim, &mut ai), Command::EndTurn);
    let (hurt, _) = frontier(49);
    assert!(!matches!(
        choose(&hurt, &mut NpcDriver::new()),
        Command::Movement(MovementOrder::MoveUnit { .. })
    ));
}

fn target(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        owner: A,
        plot: plot(3),
        difficulty: Difficulty::Prince,
    }
}

#[test]
fn recovering_a_missing_local_operation_delivers_the_live_report() {
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, scout) = camp(w, 14, 13);
        w.edit_tribe(t, |t| t.report = Some(target(city)));
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
    assert_eq!(choose(&sim, &mut NpcDriver::new()), cmd);
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().tribes()[0].report.is_none());
}

#[test]
fn assault_pairs_the_ram_then_moves_the_nearest_member_first() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge, near)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, _) = camp(w, 16, 17);
        let guard = spawn(w, C, ids.warrior, 8);
        let charge = spawn(w, C, ids.battering_ram, 8);
        let near = spawn(w, C, ids.warrior, 13);
        for id in [guard, charge, near] {
            w.edit_unit(id, |u| u.tribe = Some(t));
        }
        w.edit_tribe(t, |t| {
            t.expedition = Some(c6_state::Expedition {
                target: target(city),
                assault: true,
                members: vec![guard, near, charge],
                progress: c6_state::ExpeditionProgress::Recruited,
            })
        });
        for i in 0..192 {
            let p = PlotId::new(i);
            let m = c6_sim::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), C, p);
            w.remember_plot(C, p, m);
        }
        (guard, charge, near)
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==near),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}
