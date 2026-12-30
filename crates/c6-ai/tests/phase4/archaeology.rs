use super::*;
use c6_core::UnitKind;
use c6_rules::{Dedication, Era};
use c6_sim::progression::{self, works};
use c6_sim::state::{
    ProductionItem,
    archaeology::{Record, Source},
};
use c6_sim::{CityOrder, CultureOrder, DiplomacyOrder, MovementOrder};

fn purchase(city: CityId) -> Command {
    Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        city,
        item: ProductionItem::Unit(stock_rules().archaeology.unwrap().archaeologist),
    })
}
fn site(w: &mut WorldMut<'_>, x: u32, actor: PlayerId, water: bool) {
    let d = stock_rules().archaeology.unwrap();
    if water {
        w.set_terrain(plot(x), Terrain::Coast, false);
    }
    w.set_resource(plot(x), if water { d.shipwreck } else { d.antiquity });
    w.archaeology_mut().sites.push(Record {
        plot: plot(x),
        actor,
        opponent: Some((B, Era::Ancient)),
        source: if water {
            Source::Shipwreck
        } else {
            Source::Battle
        },
        era: Era::Medieval,
    });
}
fn setup() -> (Simulator, CityId) {
    let d = stock_rules().archaeology.unwrap();
    scenario(&[PlayerKind::Major; 3], |w| {
        let city = found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        w.add_city_building(city, d.museum);
        w.player_mut(A).unwrap().set_gold(1_000_000);
        w.player_mut(A).unwrap().civics.insert(d.history.index());
        w.edit_age(A, |a| {
            a.dedications.insert(Dedication::WishYouWereHere as usize);
        });
        site(w, 3, A, false);
        site(w, 11, B, false);
        site(w, 10, C, false);
        site(w, 13, A, true);
        city
    })
}

fn relocate(sim: &Simulator, unit: UnitId, x: u32) -> Simulator {
    let mut state = sim.state().clone();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.move_unit(unit, plot(x));
    c6_sim::visibility::refresh_all(&mut w);
    Simulator::from_snapshot(state)
}

#[test]
fn purchase_dig_resume_choose_and_theme() {
    let d = stock_rules().archaeology.unwrap();
    let (mut sim, city) = setup();
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .remembered_plot(plot(3))
            .unwrap()
            .resource,
        d.antiquity
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .remembered_plot(plot(11))
            .unwrap()
            .resource
            .is_none()
    );
    sim.execute(A, purchase(city)).unwrap();
    let assignment = sim.state().archaeology().assignments[0];
    let unit = assignment.unit;
    assert!(!c6_sim::progression::can_name_unit(
        sim.rules(),
        sim.state(),
        A,
        unit
    ));
    assert!(sim.execute(A, purchase(city)).is_err());
    assert!(
        sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
            .is_err()
    );
    assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(unit, |u| u.movement = u.movement_start);
    sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(3) }),
    )
    .unwrap();
    let score = sim.state().players().get(A).unwrap().ages.era_score;
    for (i, (x, player)) in [(3, A), (11, B), (10, C)].into_iter().enumerate() {
        if i > 0 {
            let before = sim.state().players().get(A).unwrap().ages.era_score;
            assert_eq!(sim.state().diplomacy().has_met(A, B), i > 1);
            sim = relocate(&sim, unit, x);
            assert!(sim.state().diplomacy().has_met(A, B));
            assert_eq!(
                sim.state().players().get(A).unwrap().ages.era_score,
                before + u32::from(i == 1)
            );
        }
        assert!(
            c6_sim::progression::archaeology::extractable(sim.rules(), sim.state(), A, unit,)
                .is_some()
        );
        sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
            .unwrap();
        assert!(sim.state().board().resource(plot(x)).is_none());
        assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
        assert!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(d.combustion.index())
        );
        assert!(
            sim.obligations(A)
                .contains(&Obligation::ChooseArtifactPlayer(unit))
        );
        assert!(sim.execute(A, Command::EndTurn).is_err());
        let state: GameState =
            bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
        let restored: GameState =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(restored.archaeology(), state.archaeology());
        sim = Simulator::from_snapshot(restored);
        let choices = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .artifact_player_choices()
            .collect::<Vec<_>>();
        assert_eq!(
            choices,
            if player == B {
                vec![B]
            } else {
                vec![player, B]
            }
        );
        assert!(
            sim.execute(
                A,
                Command::Culture(CultureOrder::ChooseArtifactPlayer {
                    player: PlayerId::NONE
                })
            )
            .is_err()
        );
        sim.execute(
            A,
            Command::Culture(CultureOrder::ChooseArtifactPlayer { player }),
        )
        .unwrap();
        let city = sim.state().cities().get(city).unwrap();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let progress = view
            .own_city(city.id)
            .and_then(|c| {
                c6_sim::progression::works::museum_progress(sim.rules(), sim.state(), c, d.museum)
            })
            .unwrap();
        assert_eq!(progress.slots, 3);
        assert_eq!(progress.matching as usize, i + 1);
        assert_eq!(progress.themed, i == 2);
        let source = city.works[0].slot;
        assert_eq!(
            c6_sim::progression::works::move_status(sim.rules(), sim.state(), A, source),
            Some(if i == 2 {
                works::MoveStatus::Available
            } else {
                works::MoveStatus::IncompleteMuseum
            })
        );
        assert_eq!(
            view.iter_work_slots()
                .filter(|&to| c6_sim::progression::works::prepare_move(
                    sim.rules(),
                    sim.state(),
                    A,
                    source,
                    to
                )
                .is_ok())
                .count(),
            if i == 2 { 2 } else { 0 }
        );
        let artifact = city.works[i].artifact.unwrap();
        assert_eq!(artifact.origin, player);
        assert_eq!(artifact.site.plot, plot(x));
        assert!(artifact.kind < 5);
        if i == 0 {
            let from = city.works[0].slot;
            let to = c6_sim::state::works::Slot { index: 1, ..from };
            assert!(
                sim.execute(A, Command::GreatWork(works::Order::Move { from, to }))
                    .is_err()
            );
        }
    }
    let museum = sim.state().cities().get(city).unwrap();
    assert_eq!(works::output(museum).0.culture, 1800);
    assert_eq!(works::output(museum).1, 18);
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .civic_boosts
            .contains(d.heritage.index())
    );
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        score + 6 + 1 // Three extracts with dedication, plus first contact.
    );
    assert!(sim.state().archaeology().assignments.is_empty());
    assert!(sim.state().units().get(unit).is_none());
    assert_eq!(
        sim.state().archaeology().incursions,
        vec![(B, A, sim.state().turn())]
    );
    assert_eq!(
        sim.state()
            .archaeology()
            .definition_counts()
            .iter()
            .filter(|&&n| n == 1)
            .count(),
        3
    );
    let other = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        other
            .own_city(city)
            .and_then(|c| c6_sim::progression::works::museum_progress(
                sim.rules(),
                sim.state(),
                c,
                d.museum
            ))
            .is_none()
    );
    for work in &museum.works {
        assert!(
            c6_sim::progression::works::move_status(sim.rules(), sim.state(), B, work.slot)
                .is_none()
        );
        assert!(
            other
                .iter_work_slots()
                .filter(|&to| c6_sim::progression::works::prepare_move(
                    sim.rules(),
                    sim.state(),
                    B,
                    work.slot,
                    to
                )
                .is_ok())
                .next()
                .is_none()
        );
        assert_eq!(
            sim.state()
                .archaeology()
                .excavation(work.artifact.unwrap())
                .unwrap()
                .artifact,
            work.artifact.unwrap()
        );
    }
    let from = museum.works[0].slot;
    let to = museum.works[1].slot;
    for _ in 0..2 {
        sim.execute(A, Command::GreatWork(works::Order::Move { from, to }))
            .unwrap();
    }
    assert!(sim.execute(A, purchase(city)).is_err());
}

#[test]
fn shipwreck_requires_heritage_and_home_loss_cancels_excavation() {
    let d = stock_rules().archaeology.unwrap();
    let (mut sim, city) = setup();
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    sim = relocate(&sim, unit, 13);
    assert!(
        sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
            .is_err()
    );
    let mut state = sim.state().clone();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    w.player_mut(A).unwrap().civics.insert(d.heritage.index());
    w.set_war(A, B, true);
    sim = Simulator::from_snapshot(state);
    let score = sim.state().players().get(A).unwrap().ages.era_score;
    sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
        .unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        score + 4
    );
    assert!(sim.state().archaeology().incursions.is_empty());
    let mut state = sim.state().clone();
    let before = state.archaeology().excavations.clone();
    assert_eq!(before.len(), 1);
    state.world_mut(&mut log).transfer_city(city, B);
    assert_eq!(state.archaeology().excavations, before);
    assert!(state.archaeology().assignments.is_empty());
    assert!(state.units().get(unit).is_none());
}

#[test]
fn battle_seeds_first_research_sites_once_with_spacing_and_origin() {
    let r = stock_rules();
    let d = r.archaeology.unwrap();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 8);
        for x in 0..18 {
            w.set_terrain(PlotId::new(x), Terrain::Coast, false);
        }
        spawn(w, A, UnitKind::Warrior, 7)
    });
    attack(&mut sim, unit, 8);
    let mut state = sim.state().clone();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    let record = w.state().archaeology().moments[0];
    assert_eq!(record.plot, plot(8));
    assert_eq!(record.opponent, Some((B, Era::Ancient)));
    for (player, civic, n) in [(A, d.history, 12), (B, d.history, 12), (A, d.heritage, 16)] {
        w.player_mut(player).unwrap().set_current_civic(Some(civic));
        assert_eq!(
            progression::credit_culture(&mut w, player, 1_000_000),
            Some(civic)
        );
        let s = w.state();
        let a = s.archaeology();
        assert_eq!(a.sites.len(), n);
        assert_eq!(a.site(plot(8)), Some(record));
        for (i, site) in a.sites.iter().enumerate() {
            let water = site.source == Source::Shipwreck;
            assert_eq!(
                s.board().resource(site.plot),
                Some(if water { d.shipwreck } else { d.antiquity })
            );
            assert!(
                a.sites[..i]
                    .iter()
                    .all(|other| (other.source == Source::Shipwreck) != water
                        || s.board().geometry().distance(other.plot, site.plot) > 1)
            );
        }
    }
}

#[test]
fn lost_ship_and_early_clearings_seed_separate_civic_unlocks() {
    let r = stock_rules();
    let d = r.archaeology.unwrap();
    let (mut sim, (soldier, other, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        w.place_camp(plot(6), 1);
        w.place_village(plot(10));
        for x in 13..=15 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_war(A, B, true);
        let enemy = spawn(w, B, UnitKind::Galley, 14);
        w.edit_unit(enemy, |u| u.hp = 1);
        (
            spawn(w, A, UnitKind::Warrior, 5),
            spawn(w, A, UnitKind::Warrior, 9),
            spawn(w, A, UnitKind::Galley, 13),
        )
    });
    for (unit, x) in [(soldier, 6), (other, 10)] {
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap();
    }
    attack(&mut sim, ship, 14);
    let mut state = sim.state().clone();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    let events = w.state().archaeology().moments.clone();
    assert_eq!(
        events
            .iter()
            .map(|m| (m.source, m.plot))
            .collect::<Vec<_>>(),
        vec![
            (Source::Camp, plot(6)),
            (Source::Village, plot(10)),
            (Source::Shipwreck, plot(14))
        ]
    );
    for id in [soldier, other, ship] {
        w.remove_unit(id);
    }
    c6_sim::visibility::refresh_all(&mut w);
    let remembered = w.state().players().get(A).unwrap().remembered[plot(6).index()];
    w.set_terrain(plot(6), Terrain::Plains, true);
    for (civic, remaining) in [(d.history, 1), (d.heritage, 0)] {
        let def = r.civic(civic);
        w.player_mut(A).unwrap().civic_progress[civic.index()] =
            progression::scaled_research_cost(def.cost, def.era, Era::Ancient) - 1;
        assert!(progression::boost_civic(&mut w, A, civic));
        assert_eq!(w.state().archaeology().moments.len(), remaining);
    }
    for event in events {
        assert_eq!(w.state().archaeology().site(event.plot), Some(event));
    }
    let sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.is_visible(plot(6)));
    let seen = view.remembered_plot(plot(6)).unwrap();
    assert_eq!(seen.resource, d.antiquity);
    assert_eq!(seen.terrain, remembered.terrain);
    assert_eq!(seen.hills, remembered.hills);
    assert_eq!(
        view.remembered_plot(plot(14)).unwrap().resource,
        d.shipwreck
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .remembered_plot(plot(14))
            .unwrap()
            .resource
            .is_none()
    );
}

#[test]
fn excavator_needs_an_operating_home_and_releases_capacity_on_loss() {
    let d = stock_rules().archaeology.unwrap();
    let (mut sim, city) = setup();
    let mut state = sim.state().clone();
    let mut log = c6_sim::SimRuntime::setup();
    state.world_mut(&mut log).pillage_building(city, d.museum);
    assert!(
        Simulator::from_snapshot(state)
            .execute(A, purchase(city))
            .is_err()
    );
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    let mut state = sim.state().clone();
    state.world_mut(&mut log).remove_unit(unit);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, purchase(city)).unwrap();
    let mut state = sim.state().clone();
    let new_unit = state.archaeology().assignments[0].unit;
    state
        .world_mut(&mut log)
        .remove_city_building(city, d.museum);
    assert!(state.units().get(new_unit).is_none());
    assert!(state.archaeology().assignments.is_empty());
    assert!(
        Simulator::from_snapshot(state)
            .execute(A, purchase(city))
            .is_err()
    );
}

#[test]
fn annexed_village_uses_the_triggering_player_slot_for_its_era() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        w.place_village(plot(17));
        found(w, B, 18);
    });
    assert_eq!(
        sim.state().archaeology().moments,
        vec![Record {
            plot: plot(17),
            actor: B,
            era: Era::Classical,
            source: Source::Village,
            opponent: None
        }]
    );
}

#[test]
fn excavation_warning_belongs_to_the_plot_owner_and_breaks_before_attribution() {
    use super::pacts::reload;
    use c6_sim::state::diplomacy::PromiseKind::{Excavation, Settlement};
    let (sim, city) = setup();
    let mut state = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    w.set_met(A, B);
    w.set_met(A, C);
    w.player_mut(B).unwrap().diplomatic_favor = 30;
    w.player_mut(C).unwrap().diplomatic_favor = 30;
    w.set_turn(10);
    w.archaeology_mut().sites.retain(|s| s.plot != plot(13));
    w.set_terrain(plot(13), Terrain::Grassland, false);
    site(&mut w, 13, C, false);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    sim = relocate(&sim, unit, 11);
    sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
        .unwrap();
    sim.execute(
        A,
        Command::Culture(CultureOrder::ChooseArtifactPlayer { player: B }),
    )
    .unwrap();
    let mut sim = reload(&sim, B, 11);
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::RequestPromise {
            target: A,
            kind: Excavation,
        }),
    )
    .unwrap();
    let mut sim = reload(&sim, A, 11);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::AnswerPromise {
            requester: B,
            kind: Excavation,
            accept: true,
        }),
    )
    .unwrap();
    let mut sim = relocate(&reload(&sim, A, 12), unit, 13);
    sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
        .unwrap();
    let d = sim.state().diplomacy();
    assert_eq!(d.get(A, B).grievances, 100);
    assert!(d.promise(B, A, Excavation).promise.unwrap().broken);
    assert_eq!(d.promise(B, A, Settlement).incursion, None);
    assert_eq!(d.promise(C, A, Excavation).incursion, None);
}

#[test]
fn spent_extraction_completes_before_choosing_and_leaves_hold_without_a_pending_operation() {
    let (mut sim, city) = setup();
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    sim = relocate(&sim, unit, 3);
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    let command = Command::Culture(CultureOrder::ExtractArtifact { unit });
    assert_eq!(
        sim.execute(A, command.clone()).unwrap(),
        replay.execute(A, command).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(c6_sim::movement::orders::can_wake(sim.state(), A, unit) && !v.can_cancel(unit));
    assert!(sim.state().archaeology().assignments[0].pending.is_some());
}

#[test]
fn extraction_keeps_the_site_record_after_the_map_deposit_is_gone() {
    let (mut sim, city) = setup();
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    sim = relocate(&sim, unit, 3);
    let before = sim.state().archaeology().sites.clone();
    sim.execute(A, Command::Culture(CultureOrder::ExtractArtifact { unit }))
        .unwrap();
    assert_eq!(sim.state().board().resource(plot(3)), None);
    assert_eq!(sim.state().archaeology().sites, before);
    assert!(
        !c6_sim::progression::archaeology::extractable(sim.rules(), sim.state(), A, unit,)
            .is_some()
    );
}

#[test]
fn excavation_targets_filter_unknown_occupied_closed_and_unreachable_water() {
    let r = stock_rules();
    let d = r.archaeology.unwrap();
    let (mut sim, city) = setup();
    sim.execute(A, purchase(city)).unwrap();
    let unit = sim.state().archaeology().assignments[0].unit;
    let targets = |sim: &Simulator, actor| {
        c6_sim::progression::archaeology::activation_plots(
            sim.rules(),
            sim.state(),
            actor,
            unit,
            None,
        )
        .collect::<Vec<_>>()
    };
    assert_eq!(targets(&sim, A), [plot(3)]);
    assert!(targets(&sim, B).is_empty());
    let mut state = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    w.update_player_sight(A, |p, _, _| {
        for x in [10, 11, 13] {
            p.discovered.insert(plot(x).index());
        }
    });
    w.player_mut(B)
        .unwrap()
        .civics
        .insert(r.border_civic.unwrap().index());
    spawn(&mut w, C, UnitKind::Warrior, 10);
    let sim = Simulator::from_snapshot(state);
    assert_eq!(targets(&sim, A), [plot(3)]);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.set_war(A, B, true);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Shipbuilding.index());
    let sim = Simulator::from_snapshot(state);
    assert_eq!(targets(&sim, A), [plot(3), plot(11)]);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut log)
        .player_mut(A)
        .unwrap()
        .civics
        .insert(d.heritage.index());
    let sim = Simulator::from_snapshot(state);
    assert_eq!(targets(&sim, A), [plot(3), plot(11), plot(13)]);
}
