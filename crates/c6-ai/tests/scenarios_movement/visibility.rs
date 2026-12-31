use super::*;

#[test]
fn lazy_actions_respect_ownership_and_visibility() {
    let (sim, (home, away, warrior, raider)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 14);
        let warrior = spawn(w, A, UnitKind::Warrior, 3);
        let raider = spawn(w, B, UnitKind::Warrior, 4);
        spawn(w, B, UnitKind::Warrior, 13);
        w.set_war(A, B, true);
        (home, away, warrior, raider)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_known_players().collect::<Vec<_>>(),
        [(B, PlayerKind::Major, true)]
    );
    assert!(view.iter_visible_foreign_cities().next().is_none());
    assert_eq!(
        view.iter_obligations().collect::<Vec<_>>(),
        [
            Obligation::ChooseTech,
            Obligation::ChooseCivic,
            Obligation::ChooseProduction(home)
        ]
    );
    assert!(view.iter_available_techs().next().is_some());
    assert!(view.iter_available_civics().next().is_some());
    assert!(
        view.iter_producible_items(home)
            .any(|it| it == c6_sim::state::ProductionItem::Unit(UnitKind::Scout))
    );
    assert!(view.iter_producible_items(away).next().is_none());
    assert!(view.iter_legal_step_moves(raider).next().is_none());
    assert!(view.iter_legal_attacks(raider).next().is_none());
    assert_eq!(
        view.iter_visible_foreign_units()
            .map(|u| u.id)
            .collect::<Vec<_>>(),
        [raider]
    );
    assert_eq!(
        view.iter_legal_attacks(warrior)
            .map(|a| a.target_plot)
            .collect::<Vec<_>>(),
        [plot(4)]
    );
    for to in view.iter_legal_step_moves(warrior) {
        sim.validate(
            A,
            &Command::Movement(MovementOrder::MoveUnit { unit: warrior, to }),
        )
        .unwrap();
    }
}

#[test]
fn sparse_fog_reads_legacy_dense_json_and_rejects_bad_indices() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig::default()).unwrap();
    let player = sim.state().players().get(A).unwrap();
    let mut wire = serde_json::to_value(player).unwrap();
    let dense = serde_json::to_value(&player.remembered).unwrap();
    assert!(
        serde_json::to_vec(&wire["remembered"]).unwrap().len() * 10
            < serde_json::to_vec(&dense).unwrap().len()
    );
    wire["remembered"]["entries"][0][0] = serde_json::json!(player.remembered.len());
    assert!(serde_json::from_value::<Player>(wire.clone()).is_err());
    wire["remembered"] = dense;
    assert_eq!(serde_json::from_value::<Player>(wire).unwrap(), *player);
}


#[test]
fn overlapping_sight_survives_a_move_then_fades_identically_after_resume() {
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 21);
        (
            spawn(w, A, UnitKind::Warrior, 9),
            spawn(w, A, UnitKind::Warrior, 10),
        )
    });
    let shared = plot(11);
    let command = |unit, x| Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) });
    sim.execute(A, command(first, 8)).unwrap();
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(shared.index())
    );
    sim.execute(A, command(second, 9)).unwrap();
    let mut resumed = Simulator::from_snapshot(sim.snapshot());
    for game in [&mut sim, &mut resumed] {
        game.execute(A, command(first, 7)).unwrap();
        game.execute(A, command(second, 8)).unwrap();
        let player = game.state().players().get(A).unwrap();
        assert!(!player.visible.contains(shared.index()));
        assert!(player.discovered.contains(shared.index()));
    }
    assert_eq!(sim.state(), resumed.state());
}
