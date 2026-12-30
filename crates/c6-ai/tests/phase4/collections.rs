use super::*;
use c6_core::{BuildingKind, DistrictId};
use c6_rules::{
    great_people::individuals,
    works::{Artwork::*, Object},
};
use c6_sim::MovementOrder;
use c6_sim::progression::works::{self, Order};
use c6_sim::state::{
    great_people::Past,
    works::{Slot, Work},
};

pub(super) fn venue(w: &mut WorldMut<'_>, city: CityId, x: u32, key: &str) -> BuildingKind {
    let r = stock_rules().0;
    let b = r.buildings.iter().find(|b| b.key == key).unwrap();
    w.insert_district(c6_sim::state::District {
        id: DistrictId::NONE,
        city,
        kind: b.district,
        plot: plot(x),
        construction_cost: 120,
        suspended_progress: 0,
        suspended_fraction: 0,
        repair_air_slots: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        strikes_remaining: 0,
        last_damage_turn: None,
        completed: true,
        pillaged: false,
        hp: 100,
        max_hp: 100,
        outer_hp: 0,
        outer_max_hp: 0,
    });
    w.add_city_building(city, b.kind);
    b.kind
}

pub(super) fn creator(w: &mut WorldMut<'_>, x: u32, name: &str) -> UnitId {
    let (id, d) = individuals().find(|(_, d)| d.key == name).unwrap();
    let kind = stock_rules().0.great_people_units[d.class as usize].unwrap();
    let unit = spawn(w, A, kind, x);
    w.edit_unit(unit, |u| u.charges = d.action_charges);
    let turn = w.state().turn();
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 0,
            person: id,
            turn,
            recipient: Some((A, unit)),
        })
    });
    unit
}

pub(super) fn create(s: &mut Simulator, creator: UnitId) -> Work {
    let work = PlayerView::from_simulator(s, A)
        .unwrap()
        .creatable_work(creator)
        .unwrap();
    assert!(
        PlayerView::from_simulator(s, B)
            .unwrap()
            .creatable_work(creator)
            .is_none()
    );
    let report = s
        .execute(
            A,
            Command::GreatWork(Order::Create {
                creator,
                slot: work.slot,
            }),
        )
        .unwrap();
    assert!(
        report
            .events
            .contains(&GameEvent::GreatWorkCreated { work })
    );
    assert!(
        s.state()
            .cities()
            .get(work.slot.city)
            .unwrap()
            .works
            .contains(&work)
    );
    work
}

pub(super) fn advance(s: &Simulator, turn: u32, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn);
    edit(&mut w);
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w);
    let state = bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap();
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn cathedral_can_skip_portraits_and_the_global_record_survives_loss() {
    let (mut s, (artist, city, cathedral, museum)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 4);
        found(w, B, 18);
        let cathedral = venue(w, city, 5, "cathedral");
        let museum = venue(w, city, 3, "museum_art");
        (creator(w, 5, "rembrandt_van_rijn"), city, cathedral, museum)
    });
    let t = s.state().turn();
    let first = create(&mut s, artist);
    let info = first.authorship.unwrap();
    assert_eq!(info.turn, t);
    assert_eq!(info.origin, A);
    assert_eq!(
        first.slot.venue,
        c6_sim::state::works::Venue::Building(cathedral)
    );
    assert_eq!(info.id.ordinal, 2);
    assert_eq!(info.id.object(), Some(Object::Art(Religious)));
    assert_eq!(s.state().units().get(artist).unwrap().charges, 0);
    assert_eq!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .remaining_works(artist)
            .map(|id| id.ordinal)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    s = advance(&s, t + 1, |w| {
        w.edit_works(city, |works| works.clear());
        w.edit_unit(artist, |u| u.movement = u.movement_start);
    });
    assert!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .creatable_work(artist)
            .is_none()
    );
    s.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: artist,
            to: plot(4),
        }),
    )
    .unwrap();
    s.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: artist,
            to: plot(3),
        }),
    )
    .unwrap();
    let invalid = Slot {
        city,
        venue: c6_sim::state::works::Venue::Building(museum),
        index: 2,
    };
    assert!(
        s.execute(
            A,
            Command::GreatWork(Order::Create {
                creator: artist,
                slot: invalid
            })
        )
        .is_err()
    );
    let second = create(&mut s, artist);
    assert_eq!(second.authorship.unwrap().id.ordinal, 0);
    assert_eq!(second.slot.index, 0);
    assert!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .creatable_work(artist)
            .is_none()
    );
    s = advance(&s, t + 2, |w| {
        w.edit_unit(artist, |u| u.movement = u.movement_start)
    });
    let last = create(&mut s, artist);
    assert_eq!(last.authorship.unwrap().id.ordinal, 1);
    assert_eq!(s.state().great_people().created.len(), 3);
    assert!(s.state().units().get(artist).is_none());
    let (y, tourism) = works::output(s.state().cities().get(city).unwrap());
    assert_eq!((y.culture, tourism), (400, 3));
    s = advance(&s, t + 12, |_| {});
    assert!(
        s.execute(
            A,
            Command::GreatWork(Order::Move {
                from: last.slot,
                to: first.slot
            })
        )
        .is_err()
    );
}

#[test]
fn museum_needs_matching_subtypes_and_art_lock_uses_creation_time() {
    let (mut s, (city, other, first)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 11);
        found(w, B, 20);
        venue(w, city, 4, "museum_art");
        venue(w, other, 12, "museum_art");
        (city, other, creator(w, 4, "andrey_rublev"))
    });
    let turn = s.state().turn();
    create(&mut s, first);
    let mut second = UnitId::NONE;
    let mut third = UnitId::NONE;
    let mut fourth = UnitId::NONE;
    s = advance(&s, turn + 1, |w| {
        w.move_unit(first, plot(3));
        second = creator(w, 4, "hieronymus_bosch");
        fourth = creator(w, 12, "michelangelo");
    });
    create(&mut s, second);
    let replacement = create(&mut s, fourth);
    s = advance(&s, turn + 2, |w| {
        w.move_unit(second, plot(5));
        third = creator(w, 4, "donatello");
    });
    let sculpture = create(&mut s, third);
    let output = |sim: &Simulator| {
        let (y, t) = works::output(sim.state().cities().get(city).unwrap());
        (y.culture, t)
    };
    assert_eq!(output(&s), (900, 6));
    let swap = Command::GreatWork(Order::Move {
        from: replacement.slot,
        to: sculpture.slot,
    });
    s = advance(&s, turn + 11, |_| {});
    let c6_sim::state::works::Venue::Building(museum) = sculpture.slot.venue else {
        unreachable!()
    };
    let view = PlayerView::from_simulator(&s, A).unwrap();
    assert_eq!(view.museum_progress(city, museum).unwrap().matching, 2);
    assert_eq!(
        view.work_move_status(replacement.slot),
        Some(works::MoveStatus::Available)
    );
    assert_eq!(
        view.work_move_status(sculpture.slot),
        Some(works::MoveStatus::ArtLocked { turns: 1 })
    );
    assert!(
        !view
            .iter_work_destinations(replacement.slot)
            .any(|to| to == sculpture.slot)
    );
    assert!(
        !PlayerView::from_simulator(&s, A)
            .unwrap()
            .can_move_work(replacement.slot, sculpture.slot)
    );
    assert!(s.execute(A, swap.clone()).is_err());
    s = advance(&s, turn + 12, |_| {});
    assert!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .can_move_work(replacement.slot, sculpture.slot)
    );
    assert!(
        !PlayerView::from_simulator(&s, B)
            .unwrap()
            .can_move_work(replacement.slot, sculpture.slot)
    );
    let report = s.execute(A, swap.clone()).unwrap();
    let view = PlayerView::from_simulator(&s, A).unwrap();
    assert!(view.museum_progress(city, museum).unwrap().themed);
    assert!(
        view.iter_work_destinations(replacement.slot)
            .any(|to| to == sculpture.slot)
    );
    let updates: Vec<_> = report
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                GameEvent::GreatWorkMoved { .. } | GameEvent::ResearchBoosted { .. }
            )
        })
        .collect();
    assert!(
        matches!(&updates[..], [
        GameEvent::GreatWorkMoved { from, work: displaced },
        GameEvent::ResearchBoosted { .. },
        GameEvent::GreatWorkMoved { from: other, work: delivered }
    ] if *from == sculpture.slot && *other == replacement.slot
        && displaced.slot == replacement.slot && displaced.authorship == sculpture.authorship
        && delivered.slot == sculpture.slot && delivered.authorship == replacement.authorship),
        "{updates:?}"
    );
    assert_eq!(output(&s), (1800, 12));
    assert!(
        s.state()
            .players()
            .get(A)
            .unwrap()
            .civic_boosts
            .contains(stock_rules().0.archaeology.unwrap().heritage.index())
    );
    assert_eq!(
        s.state().cities().get(other).unwrap().works[0].authorship,
        sculpture.authorship
    );
    s.execute(A, swap).unwrap();
    assert_eq!(output(&s), (900, 6));
}

#[test]
fn a_general_with_one_writing_and_no_action_charges_can_publish() {
    let (mut s, (city, general, blocker)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 20);
        (
            city,
            creator(w, 3, "sun_tzu"),
            spawn(w, A, stock_rules().1.builder, 3),
        )
    });
    assert!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .creatable_work(general)
            .is_none()
    );
    let activate = Command::Unit(UnitOrder::ActivateGreatPerson { unit: general });
    assert!(
        !PlayerView::from_simulator(&s, A)
            .unwrap()
            .can_activate_great_person(general)
    );
    assert!(s.validate(A, &activate).is_err());
    s = advance(&s, 4, |w| {
        w.remove_unit(blocker);
    });
    // Both command forms publish the identical work and retire the general.
    assert!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .can_activate_great_person(general)
    );
    assert!(
        !PlayerView::from_simulator(&s, B)
            .unwrap()
            .can_activate_great_person(general)
    );
    let mut automatic = Simulator::from_snapshot(s.snapshot()).with_runtime_verification(true);
    let report = automatic.execute(A, activate).unwrap();
    let work = create(&mut s, general);
    assert!(
        report
            .events
            .contains(&GameEvent::GreatWorkCreated { work })
    );
    assert_eq!(
        bincode::serialize(s.state()).unwrap(),
        bincode::serialize(automatic.state()).unwrap()
    );
    assert_eq!(work.authorship.unwrap().id.object(), Some(Object::Writing));
    assert!(s.state().units().get(general).is_none());
    assert_eq!(works::output(s.state().cities().get(city).unwrap()).1, 2);
}

#[test]
fn bibliotheque_has_separate_writing_art_and_music_pairs() {
    for (name, index) in [("homer", 0), ("donatello", 2), ("antonio_vivaldi", 4)] {
        let (mut s, (city, building, creator)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 20);
            (
                city,
                venue(w, city, 4, "queens_bibliotheque"),
                creator(w, 4, name),
            )
        });
        let work = create(&mut s, creator);
        assert_eq!(
            work.slot,
            Slot {
                city,
                venue: c6_sim::state::works::Venue::Building(building),
                index
            }
        );
        if index != 2 {
            let to = Slot {
                city,
                venue: c6_sim::state::works::Venue::Building(building),
                index: index + 1,
            };
            s.execute(
                A,
                Command::GreatWork(Order::Move {
                    from: work.slot,
                    to,
                }),
            )
            .unwrap();
            s.execute(
                A,
                Command::GreatWork(Order::Move {
                    from: to,
                    to: work.slot,
                }),
            )
            .unwrap();
        }
    }
}

fn wonder(key: &str) -> c6_core::WonderKind {
    stock_rules()
        .0
        .wonders
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

#[test]
fn mixed_wonder_slots_enforce_object_and_city_in_commands_and_view() {
    use c6_sim::state::works::Venue::Wonder;
    let broadway = wonder("broadway");
    let bolshoi = wonder("bolshoi_theatre");
    let (mut s, (home, other, musician, writer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let other = found(w, A, 10);
        found(w, B, 18);
        w.complete_wonder(broadway, home, plot(4));
        w.complete_wonder(bolshoi, other, plot(11));
        (
            home,
            other,
            creator(w, 4, "antonio_vivaldi"),
            creator(w, 11, "homer"),
        )
    });
    let music = create(&mut s, musician);
    assert_eq!(
        music.slot,
        Slot {
            city: home,
            venue: Wonder(broadway),
            index: 1
        }
    );
    let book = create(&mut s, writer);
    assert_eq!(
        book.slot,
        Slot {
            city: other,
            venue: Wonder(bolshoi),
            index: 0
        }
    );
    let command = |from, to| Command::GreatWork(Order::Move { from, to });
    let empty = Slot {
        index: 0,
        ..music.slot
    };
    let forged = Slot {
        city: other,
        ..empty
    };
    let view = PlayerView::from_simulator(&s, A).unwrap();
    assert_eq!(
        view.iter_work_slots()
            .filter(|slot| matches!(slot.venue, Wonder(_)))
            .count(),
        5
    );
    assert!(!view.can_move_work(music.slot, empty));
    assert!(!view.can_move_work(book.slot, forged));
    assert!(view.can_move_work(book.slot, empty));
    assert!(s.execute(A, command(music.slot, empty)).is_err());
    assert!(s.execute(A, command(book.slot, forged)).is_err());
    s.execute(A, command(book.slot, empty)).unwrap();
    s = advance(&s, s.state().turn() + 1, |w| {
        w.edit_unit(musician, |u| u.movement = u.movement_start)
    });
    let second = create(&mut s, musician);
    assert_eq!(
        second.slot,
        Slot {
            index: 2,
            ..music.slot
        }
    );
    s = advance(&s, s.state().turn() + 1, |w| {
        w.transfer_city(home, B);
    });
    assert!(
        !PlayerView::from_simulator(&s, A)
            .unwrap()
            .iter_work_slots()
            .any(|slot| slot == empty)
    );
    assert!(
        PlayerView::from_simulator(&s, B)
            .unwrap()
            .iter_work_slots()
            .any(|slot| slot == empty)
    );
    assert_eq!(s.state().cities().get(home).unwrap().works.len(), 3);
}

#[test]
fn automatic_theme_applies_to_full_two_slot_wonder_only() {
    let (mut s, (home, writer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 20);
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Kristina));
        w.complete_wonder(wonder("great_library"), home, plot(4));
        (home, creator(w, 4, "homer"))
    });
    let output = |s: &Simulator| {
        let (y, t) =
            works::owner_output(s.rules(), s.state(), s.state().cities().get(home).unwrap());
        (y.culture, t)
    };
    create(&mut s, writer);
    assert_eq!(output(&s), (200, 2));
    s = advance(&s, s.state().turn() + 1, |w| {
        w.edit_unit(writer, |u| u.movement = u.movement_start)
    });
    create(&mut s, writer);
    assert_eq!(output(&s), (800, 8));
    s = advance(&s, s.state().turn() + 1, |w| {
        w.player_mut(A).unwrap().set_leader(None)
    });
    assert_eq!(output(&s), (400, 4));
}

#[test]
fn hermitage_keeps_full_duplicate_artist_output() {
    let (mut s, (home, artist)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 20);
        w.complete_wonder(wonder("hermitage"), home, plot(4));
        (home, creator(w, 4, "donatello"))
    });
    for index in 0..3 {
        s = advance(&s, s.state().turn() + 1, |w| {
            w.edit_unit(artist, |u| u.movement = u.movement_start)
        });
        assert_eq!(create(&mut s, artist).slot.index, index);
    }
    let (y, t) = works::output(s.state().cities().get(home).unwrap());
    assert_eq!((y.culture, t), (900, 6));
}

#[test]
fn babylon_artists_theme_three_landscapes_after_reload() {
    let (mut sim, (city, museum, first)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let museum = venue(w, city, 4, "museum_art");
        (city, museum, creator(w, 4, "kamal_ud_din_behzad"))
    });
    let turn = sim.state().turn();
    let mut artist = first;
    for (i, name) in ["hasegawa_tohaku", "wassily_kandinsky"]
        .into_iter()
        .enumerate()
    {
        create(&mut sim, artist);
        sim = advance(&sim, turn + i as u32 + 1, |w| {
            w.move_unit(artist, plot(3 + 2 * i as u32));
            artist = creator(w, 4, name);
        });
    }
    let report = sim
        .execute(
            A,
            Command::Unit(UnitOrder::ActivateGreatPerson { unit: artist }),
        )
        .unwrap();
    let updates: Vec<_> = report
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                GameEvent::GreatWorkCreated { .. } | GameEvent::ResearchBoosted { .. }
            )
        })
        .collect();
    assert!(
        matches!(&updates[..], [GameEvent::ResearchBoosted {..}, GameEvent::GreatWorkCreated {work}] if work.creator == artist),
        "{updates:?}"
    );
    sim = advance(&sim, turn + 3, |_| {});
    let c = sim.state().cities().get(city).unwrap();
    assert!(works::themed(
        stock_rules().0,
        c,
        c6_sim::state::works::Venue::Building(museum)
    ));
    let (y, t) = works::output(c);
    assert_eq!((y.culture, t), (1800, 24));
}

#[test]
fn same_museum_swap_waits_for_the_second_placement_to_inspire() {
    use c6_rules::{WorkKind, works::WorkId};
    use c6_sim::state::works::{Authorship, Venue};
    // Start with a full collection and no prior placement signal.
    let (mut sim, (from, to)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 20);
        let museum = venue(w, city, 4, "museum_art");
        let slot = |index| Slot {
            city,
            venue: Venue::Building(museum),
            index,
        };
        w.set_turn(195);
        for (index, (name, ordinal, turn)) in [
            ("hasegawa_tohaku", 0, 185),
            ("kamal_ud_din_behzad", 1, 121),
            ("qiu_ying", 2, 164),
        ]
        .into_iter()
        .enumerate()
        {
            let person = individuals().find(|(_, p)| p.key == name).unwrap().0;
            let id = WorkId { person, ordinal };
            w.edit_great_people(|g| g.created.push(id));
            w.edit_works(city, |v| {
                v.push(Work {
                    authorship: Some(Authorship {
                        id,
                        origin: B,
                        turn,
                    }),
                    slot: slot(index as u8),
                    creator: UnitId::NONE,
                    kind: WorkKind::Art,
                    artifact: None,
                    relic: None,
                    movable_on: turn + 10,
                })
            });
        }
        (slot(0), slot(1))
    });
    let report = sim
        .execute(A, Command::GreatWork(Order::Move { from, to }))
        .unwrap();
    let updates: Vec<_> = report
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                GameEvent::GreatWorkMoved { .. } | GameEvent::ResearchBoosted { .. }
            )
        })
        .collect();
    assert!(
        matches!(&updates[..], [
        GameEvent::GreatWorkMoved { work: first,.. },
        GameEvent::ResearchBoosted { .. },
        GameEvent::GreatWorkMoved { work: second,.. }
    ] if first.slot == from && second.slot == to),
        "{updates:?}"
    );
}

#[test]
fn museum_progress_uses_artist_order_and_counts_every_slot_for_automatic_themes() {
    let (mut sim, (city, museum, artist)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 20);
        let museum = venue(w, city, 4, "museum_art");
        (city, museum, creator(w, 4, "donatello"))
    });
    let progress = |sim: &Simulator| {
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .museum_progress(city, museum)
            .unwrap()
    };
    let turn = sim.state().turn();
    create(&mut sim, artist);
    sim = advance(&sim, turn + 1, |w| {
        w.edit_unit(artist, |u| u.movement = u.movement_start);
    });
    create(&mut sim, artist);
    assert_eq!(progress(&sim).matching, 1);
    sim = advance(&sim, turn + 2, |w| {
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Kristina));
        w.edit_unit(artist, |u| u.movement = u.movement_start);
    });
    assert_eq!(progress(&sim).matching, 2);
    assert!(!progress(&sim).themed);
    create(&mut sim, artist);
    assert_eq!(progress(&sim).matching, 3);
    assert!(progress(&sim).themed);
}
