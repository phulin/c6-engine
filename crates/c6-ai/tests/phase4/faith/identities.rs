use super::*;
use c6_rules::ReligionKind::{self, *};
use c6_state::congress::{Issue::WorldReligion, Resolution, Target, Vote};

fn checkpoint(sim: &Simulator, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    edit(&mut s.world_mut(&mut DeltaLog::new()));
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

fn start() -> (Simulator, [(CityId, UnitId); 2]) {
    let (rules, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_climate(|c| c.map_size = Some(c6_state::climate::MapSize::Duel));
        [
            (A, 2, ids.belief_god_of_craftsmen),
            (B, 18, ids.belief_fertility_rites),
        ]
        .map(|(actor, x, belief)| {
            let city = found(w, actor, x);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                rules,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: ids.holy_site,
                    plot: plot(x + 1),
                },
            );
            w.player_mut(actor).unwrap().set_pantheon(Some(belief));
            (city, spawn(w, actor, ids.great_prophet, x + 1))
        })
    })
}

fn order(actor: PlayerId, prophet: UnitId, kind: ReligionKind, name: Option<&str>) -> Command {
    let ids = stock_rules().1;
    let (founder_belief, follower_belief) = if actor == A {
        (ids.belief_tithe, ids.belief_work_ethic)
    } else {
        (belief("scripture"), ids.belief_choral_music)
    };
    Command::Religion(ReligionOrder::FoundReligionAs {
        prophet,
        kind,
        custom_name: name.map(str::to_owned),
        founder_belief,
        follower_belief,
    })
}

#[test]
fn founding_rejects_invalid_names_and_claimed_icons_but_accepts_duplicate_names() {
    let (mut sim, [(_, a), (_, b)]) = start();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.founding_religions(a).eq(ReligionKind::ALL));
    assert_eq!(view.founding_religions(b).count(), 0);
    assert_eq!(
        view.founding_religions(a)
            .filter(|k| k.requires_custom_name())
            .count(),
        12
    );
    let before = sim.snapshot();
    for (kind, name) in [
        (Custom1, None),
        (Custom1, Some("")),
        (Custom1, Some("   ")),
        (Custom2, Some("SET RELIGION NAME")),
        (Custom1, Some("123456789012345678901234567890123")),
        (Buddhism, Some("Renamed")),
    ] {
        assert!(sim.execute(A, order(A, a, kind, name)).is_err());
        assert_eq!(sim.state(), &before);
    }
    let name = "星".repeat(32);
    sim.execute(A, order(A, a, Custom12, Some(&name))).unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    let view = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        view.founding_religions(b)
            .eq(ReligionKind::ALL.into_iter().take(23))
    );
    let before = sim.snapshot();
    assert!(
        sim.execute(B, order(B, b, Custom12, Some("Other")))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
    sim.execute(B, order(B, b, Custom1, Some(&name))).unwrap();
    let sim = checkpoint(&sim, |_| {});
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let mut identities = view
        .founded_religions()
        .map(|id| view.religion_identity(id).unwrap());
    for kind in [Custom12, Custom1] {
        let identity = identities.next().unwrap();
        assert_eq!(identity.kind(), kind);
        assert_eq!(identity.name(), name);
    }
}

#[test]
fn first_free_named_driver_choice_skips_an_explicit_claim() {
    let (mut sim, [(_, a), (_, b)]) = start();
    sim.execute(A, order(A, a, Buddhism, None)).unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    assert!(sim.validate(B, &order(B, b, Buddhism, None)).is_err());
    let ids = stock_rules().1;
    sim.execute(
        B,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet: b,
            founder_belief: belief("scripture"),
            follower_belief: ids.belief_choral_music,
        }),
    )
    .unwrap();
    let second = sim.state().players().get(B).unwrap().religion.unwrap();
    assert_eq!(
        sim.state().religion_identity(second).unwrap().kind(),
        Catholicism
    );
}

#[test]
fn congress_breaks_ties_by_definition_but_city_ties_follow_arrival_across_transfer() {
    let (sim, [(home, a), (other, b)]) = start();
    // The later player goes first and chooses a higher definition index.
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    sim.execute(B, order(B, b, Custom8, Some("Eastern Orthodoxy")))
        .unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(A));
    sim.execute(A, order(A, a, Orthodoxy, None)).unwrap();
    let [roman, chinese] = [A, B].map(|p| sim.state().players().get(p).unwrap().religion.unwrap());
    let mut sim = checkpoint(&sim, |w| {
        w.set_world_era(c6_rules::Era::Medieval);
        w.edit_congress(|c| {
            c.agenda = vec![WorldReligion];
            c.next_session = 31;
        });
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.congress_targets(WorldReligion),
        [Target::Religion(chinese), Target::Religion(roman)]
    );
    assert_eq!(
        view.religion_identity(roman).unwrap().name(),
        view.religion_identity(chinese).unwrap().name()
    );
    for (actor, id) in [(A, chinese), (B, roman)] {
        sim.execute(
            actor,
            Command::Vote(Vote {
                choice: Resolution {
                    target: Target::Religion(id),
                    support: true,
                },
                votes: 1,
            }),
        )
        .unwrap();
        sim = checkpoint(&sim, |_| {});
    }
    assert_eq!(
        sim.state().congress().resolutions[0].target,
        Target::Religion(roman)
    );
    let sim = checkpoint(&sim, |w| {
        for (city, first, late) in [(home, roman, chinese), (other, chinese, roman)] {
            w.edit_city(city, |c| {
                let pressure = c.pressure_q8(first);
                c.add_pressure_q8(late, pressure);
                assert_eq!(c.followers(late), 1);
                assert_eq!(c.majority_religion(), Some(late));
            });
        }
        w.transfer_city(other, A);
    });
    let s = sim.state();
    assert_eq!(
        s.cities().get(other).unwrap().majority_religion(),
        Some(roman)
    );
    assert_eq!(s.religions().get(chinese).unwrap().holy_city, other);
    assert_eq!(s.religion_identity(chinese).unwrap().kind(), Custom8);
    assert_eq!(
        lifecycle::live_score(sim.rules(), s, A).foreign_conversions,
        0
    );
    assert_eq!(
        lifecycle::live_score(sim.rules(), s, B).foreign_conversions,
        1
    );
    assert_eq!(lifecycle::live_score(sim.rules(), s, B).beliefs, 2);
}

fn select(belief: BeliefId) -> Command {
    Command::Religion(ReligionOrder::AddBelief { belief })
}

#[test]
fn human_choices_are_private_until_committed_and_earned_slots_limit_evangelization() {
    use Obligation::{ChooseBelief, ChooseReligion};
    let (sim, [(city, prophet), _]) = start();
    let ids = stock_rules().1;
    let mut sim = checkpoint(&sim, |w| {
        w.player_mut(A)
            .unwrap()
            .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    });
    let define = Command::Religion(ReligionOrder::DefineReligion {
        kind: Custom2,
        custom_name: Some("Luna".into()),
    });
    let activate = Command::Religion(ReligionOrder::ActivateProphet { prophet });
    assert!(sim.validate(A, &define).is_err());
    sim.execute(A, activate).unwrap();
    sim = checkpoint(&sim, |_| {});
    assert_eq!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(ChooseReligion))
    );
    assert!(sim.validate(A, &Command::ForceEndTurn).is_ok());
    let home = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(home.player().religion_progress.holy_plot, Some(plot(2)));
    assert!(home.pending_religions().eq(ReligionKind::ALL));
    assert_eq!(home.pending_beliefs().count(), 0);
    assert!(home.own_city(city).unwrap().majority_religion().is_none());
    let away = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(away.pending_religions().count(), 0);
    assert_eq!(away.founded_religions().count(), 0);
    assert!(sim.validate(A, &select(ids.belief_work_ethic)).is_err());
    sim.execute(A, define.clone()).unwrap();
    sim = checkpoint(&sim, |_| {});
    assert!(sim.validate(A, &define).is_err());
    assert_eq!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(ChooseBelief))
    );
    let home = PlayerView::from_simulator(&sim, A).unwrap();
    let id = home.player().religion.unwrap();
    assert_eq!(
        home.player().religion_progress.founded_turn,
        Some(home.turn())
    );
    assert_eq!(home.own_city(city).unwrap().majority_religion(), Some(id));
    assert_eq!(home.live_score().beliefs, 0);
    assert_eq!(home.pending_beliefs().count(), 9);
    assert!(
        home.pending_beliefs()
            .all(|b| home.rules().belief(b).kind == c6_rules::BeliefKind::Follower)
    );
    assert!(sim.validate(A, &select(ids.belief_tithe)).is_err());
    sim.execute(A, select(ids.belief_work_ethic)).unwrap();
    sim = checkpoint(&sim, |_| {});
    assert!(sim.obligations(A).contains(&ChooseBelief));
    assert!(sim.validate(A, &select(ids.belief_choral_music)).is_err());
    let worship = belief("mosque");
    sim.execute(A, select(worship)).unwrap();
    assert!(sim.validate(A, &select(ids.belief_tithe)).is_err());
    assert!(!sim.obligations(A).contains(&ChooseBelief));
    let mut apostles = Vec::new();
    sim = checkpoint(&sim, |w| {
        for x in [1, 2, 3] {
            let unit = spawn(w, A, ids.apostle, x);
            w.edit_unit(unit, |u| u.religion = Some(id));
            apostles.push(unit);
        }
    });
    for &apostle in &apostles[..2] {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(view.can_evangelize(apostle));
        sim.execute(A, Command::Religion(ReligionOrder::Evangelize { apostle }))
            .unwrap();
        sim = checkpoint(&sim, |_| {});
        assert!(sim.state().units().get(apostle).is_none());
    }
    let home = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!home.can_evangelize(apostles[2]));
    assert_eq!(home.live_score().beliefs, 2);
    assert_eq!(home.player().religion_progress.unspent_beliefs, 2);
    let before = home.player().ages.era_score;
    let enhancer = belief("scripture");
    sim.execute(A, select(enhancer)).unwrap();
    sim = checkpoint(&sim, |_| {});
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        before + 4
    );
    assert!(sim.obligations(A).contains(&ChooseBelief));
    sim.execute(A, select(ids.belief_tithe)).unwrap();
    let away = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(away.religion_beliefs(id).eq([
        ids.belief_work_ethic,
        worship,
        enhancer,
        ids.belief_tithe
    ]));
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        before + 4
    );
    assert!(!sim.obligations(A).contains(&ChooseBelief));
}

#[test]
fn human_pantheon_notification_waits_for_income_and_the_reserved_seat() {
    let ids = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        for actor in [A, B] {
            let mut p = w.player_mut(actor).unwrap();
            p.set_human_difficulty(Some(c6_rules::Difficulty::Prince));
            p.set_faith(2500);
        }
    });
    assert!(sim.obligations(A).is_empty());
    assert_eq!(sim.state().pantheon_founder(), Some(A));
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    assert_eq!(sim.state().pantheon_founder(), Some(B));
    sim.execute(A, Command::EndTurn).unwrap();
    sim = checkpoint(&sim, |_| {});
    assert_eq!(sim.obligations(B), [Obligation::ChoosePantheon]);
    assert_eq!(
        sim.validate(B, &Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ChoosePantheon))
    );
    sim.execute(
        B,
        Command::Religion(ReligionOrder::FoundPantheon {
            belief: ids.belief_fertility_rites,
        }),
    )
    .unwrap();
    assert!(sim.obligations(B).is_empty());
}

#[test]
fn missionary_zeal_grants_founders_existing_foreign_faith_units_both_movement_exemptions() {
    let (mut sim, [(_, a), (_, b)]) = start();
    let ids = stock_rules().1;
    sim = checkpoint(&sim, |w| w.set_active_player(B));
    sim.execute(B, order(B, b, Buddhism, None)).unwrap();
    let foreign = sim.state().players().get(B).unwrap().religion.unwrap();
    let mut unit = UnitId::NONE;
    sim = checkpoint(&sim, |w| {
        w.set_active_player(A);
        w.set_river(plot(4), c6_core::Direction::East);
        w.set_terrain(plot(5), Terrain::Grassland, true);
        unit = spawn(w, A, ids.missionary, 4);
        w.edit_unit(unit, |u| u.religion = Some(foreign));
    });
    sim.execute(
        A,
        Command::Religion(ReligionOrder::ActivateProphet { prophet: a }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Religion(ReligionOrder::DefineReligion {
            kind: Catholicism,
            custom_name: None,
        }),
    )
    .unwrap();
    sim.execute(A, select(ids.belief_work_ethic)).unwrap();
    let walk = Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) });
    let mut before = checkpoint(&sim, |_| {});
    before.execute(A, walk.clone()).unwrap();
    assert_eq!(
        before.state().units().get(unit).unwrap().movement,
        MovementPoints::ZERO
    );
    sim.execute(A, select(belief("missionary_zeal"))).unwrap();
    sim.execute(A, walk).unwrap();
    assert_eq!(
        sim.state().units().get(unit).unwrap().movement,
        MovementPoints::from_whole(3)
    );
}

#[test]
fn pending_holy_coordinates_survive_resettlement_but_the_site_must_still_exist_to_convert() {
    let (mut sim, [(original, prophet), _]) = start();
    sim.execute(
        A,
        Command::Religion(ReligionOrder::ActivateProphet { prophet }),
    )
    .unwrap();
    sim = checkpoint(&sim, |w| {
        found(w, A, 9);
        w.remove_city(original).unwrap();
        found(w, A, 2);
        let mut runtime = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, w, &mut runtime);
    });
    sim.execute(
        A,
        Command::Religion(ReligionOrder::DefineReligion {
            kind: Shinto,
            custom_name: None,
        }),
    )
    .unwrap();
    let state = sim.state();
    let (replacement, city) = state.city_at_plot(plot(2)).unwrap();
    let religion = state.players().get(A).unwrap().religion.unwrap();
    assert_ne!(original, replacement);
    assert_eq!(
        state.religions().get(religion).unwrap().holy_city,
        replacement
    );
    assert_eq!(city.pressure_q8(religion), 0);
}

#[test]
fn overlapping_prophet_activations_reserve_neither_the_identity_nor_the_beliefs() {
    let (mut sim, [(_, a), (_, b)]) = start();
    for (actor, prophet) in [(A, a), (B, b)] {
        sim = checkpoint(&sim, |w| w.set_active_player(actor));
        sim.execute(
            actor,
            Command::Religion(ReligionOrder::ActivateProphet { prophet }),
        )
        .unwrap();
        assert_eq!(
            sim.state()
                .players()
                .get(actor)
                .unwrap()
                .religion_progress
                .unspent_beliefs,
            2
        );
        assert!(sim.state().religions().is_empty());
    }
    let define = |kind| {
        Command::Religion(ReligionOrder::DefineReligion {
            kind,
            custom_name: None,
        })
    };
    let ids = stock_rules().1;
    sim.execute(B, define(Buddhism)).unwrap();
    sim.execute(B, select(ids.belief_work_ethic)).unwrap();
    sim.execute(B, select(ids.belief_tithe)).unwrap();
    sim = checkpoint(&sim, |w| w.set_active_player(A));
    assert!(sim.execute(A, define(Buddhism)).is_err());
    sim.execute(A, define(Catholicism)).unwrap();
    for (taken, free) in [
        (ids.belief_work_ethic, ids.belief_choral_music),
        (ids.belief_tithe, belief("pilgrimage")),
    ] {
        let before = sim.snapshot();
        assert!(sim.execute(A, select(taken)).is_err());
        assert_eq!(sim.state(), &before);
        sim.execute(A, select(free)).unwrap();
    }
    assert_eq!(sim.state().religions().len(), 2);
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .religion_progress
            .unspent_beliefs,
        0
    );
}

#[test]
fn named_prophet_reports_once_and_refreshes_the_remaining_guard() {
    let (base, [(_, prophet), _]) = start();
    let (person, def) = c6_rules::great_people::individuals()
        .find(|(_, d)| d.key == "zoroaster")
        .unwrap();
    let mut guard = UnitId::NONE;
    let sim = checkpoint(&base, |w| {
        guard = spawn(w, A, stock_rules().1.warrior, 3);
        w.link_escort(guard, prophet);
        w.edit_unit(guard, |u| {
            u.movement_start = c6_core::MovementPoints::from_whole(1)
        });
        w.edit_great_people(|g| {
            g.past.push(c6_state::great_people::Past {
                person,
                cost: 60,
                turn: 25,
                recipient: Some((A, prophet)),
            })
        });
    });
    for cmd in [
        Command::Religion(ReligionOrder::ActivateProphet { prophet }),
        order(A, prophet, Buddhism, None),
    ] {
        let mut sim = checkpoint(&sim, |_| {});
        let report = sim.execute(A, cmd).unwrap();
        assert_eq!(
            report.events.first(),
            Some(&GameEvent::GreatPersonActivated {
                unit: prophet,
                class: def.class,
                person
            })
        );
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| matches!(e, GameEvent::GreatPersonActivated { .. }))
                .count(),
            1
        );
        let survivor = sim.state().units().get(guard).unwrap();
        assert!(survivor.escort.is_none() && !survivor.has_moved);
        assert_eq!(survivor.movement_start, survivor.movement);
    }
}
