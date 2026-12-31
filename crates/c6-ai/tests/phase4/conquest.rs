use super::pacts::reload;
use super::*;
use c6_core::UnitKind;
use c6_rules::Era;
use c6_sim::diplomacy::deals::Order::{Accept, Offer};
use c6_sim::state::diplomacy::{CitySettlement, Deal, Terms, WarCause};
use c6_sim::{CityOrder, DiplomacyOrder};
const MAJOR: PlayerKind = PlayerKind::Major;
const MINOR: PlayerKind = PlayerKind::CityState;

fn resolve(sim: &mut Simulator, city: CityId, disposition: Choice) {
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture { city, disposition }),
    )
    .unwrap();
}
fn pending(
    cause: WarCause,
    setup: impl FnOnce(&mut WorldMut<'_>, CityId, CityId),
) -> (Simulator, CityId) {
    let (mut sim, (target, unit)) = scenario(&[MAJOR; 3], |w| {
        let home = found(w, A, 2);
        found(w, B, 14);
        found(w, C, 20);
        let target = found(w, B, 8);
        w.set_city_hp(target, 1);
        w.set_turn(1);
        w.begin_war(A, B, cause);
        w.set_met(A, C);
        w.set_met(B, C);
        w.add_deal(Deal {
            from: B,
            to: C,
            active: true,
            expires: 31,
            terms: Terms {
                friendship: true,
                ..Default::default()
            },
        });
        setup(w, home, target);
        (target, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    (sim, target)
}
fn points(sim: &Simulator, observer: PlayerId) -> i32 {
    sim.state().diplomacy().get(A, observer).grievances
}
fn terms(sim: &Simulator) -> Terms {
    c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).unwrap()
}
fn agree(mut sim: Simulator, terms: Terms) -> Simulator {
    sim.execute(A, Command::Deal(Offer { to: B, terms }))
        .unwrap();
    let mut sim = reload(&sim, B, 12);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    sim
}

#[test]
fn cause_changes_keep_and_raze_and_only_keep_records_the_original_shares() {
    use WarCause::*;
    for (cause, keep, raze) in [
        (Formal, 50, 150),
        (Surprise, 75, 225),
        (Holy, 25, 25),
        (Colonial, 25, 150),
        (Territorial, 37, 75),
        (GoldenAge, 12, 150),
        (Ideological, 25, 75),
        (Retribution, 25, 100),
        (Reconquest, 50, 150),
        (Liberation, 50, 150),
        (Protectorate, 50, 150),
        (DefensivePact, 50, 150),
    ] {
        let (mut sim, city) = pending(cause, |_, _, _| {});
        assert_eq!(points(&sim, B), 0);
        let mut branch = reload(&sim, A, 1);
        resolve(&mut branch, city, Choice::Raze);
        assert!(branch.state().cities().get(city).is_none());
        assert_eq!(
            (points(&branch, B), points(&branch, C)),
            (raze, raze / 4),
            "{cause:?}"
        );
        resolve(&mut sim, city, Choice::Keep);
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.occupied);
        assert_eq!(
            c.occupation_grievances,
            [(B, keep), (C, keep / 4)],
            "{cause:?}"
        );
        assert_eq!((points(&sim, B), points(&sim, C)), (keep, keep / 4));
    }
}

#[test]
fn size_discount_rounds_down_before_defensive_and_friend_shares() {
    let (mut sim, city) = pending(WarCause::Surprise, |w, home, _| {
        w.set_city_population(home, 13);
        w.add_grievances(B, A, 40);
    });
    resolve(&mut sim, city, Choice::Keep);
    // Four cities average 4. 75 - floor(75 * 3/4) = 19.
    assert_eq!((points(&sim, B), points(&sim, C)), (19, 1));
}

#[test]
fn peace_cannot_bypass_an_outstanding_offer_or_its_cession_charges() {
    let (mut sim, city) = pending(WarCause::Territorial, |_, _, _| {});
    resolve(&mut sim, city, Choice::Keep);
    assert!(c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).is_none());
    let mut sim = reload(&sim, A, 11);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_deal(0);
    let offer = terms(&sim);
    assert_eq!(
        offer.peace.as_ref().unwrap()[0].settlement,
        CitySettlement::Cede
    );
    let settled = agree(Simulator::from_snapshot(state), offer.clone());
    assert_eq!((points(&settled, B), points(&settled, C)), (74, 18));
    assert!(!settled.state().is_at_war(A, B));
    assert!(!settled.state().cities().get(city).unwrap().occupied);
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: offer,
        }),
    )
    .unwrap();
    assert!(
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::MakePeace { target: B })
        )
        .is_err()
    );
    assert!(sim.state().cities().get(city).unwrap().occupied);
    assert_eq!((points(&sim, B), points(&sim, C)), (37, 9));
    super::pacts::accept_peace(&mut sim, A, B);
    assert!(!sim.state().cities().get(city).unwrap().occupied);
    assert!(
        !sim.state()
            .diplomacy()
            .deals()
            .iter()
            .any(|d| d.between(A, B))
    );
    assert_eq!((points(&sim, B), points(&sim, C)), (74, 18));
}

#[test]
fn return_transfers_city_and_refunds_only_outstanding_grievances() {
    let (mut sim, city) = pending(WarCause::Formal, |w, _, _| {
        w.add_grievances(A, B, 5);
        w.add_grievances(C, A, 10);
    });
    resolve(&mut sim, city, Choice::Keep);
    let sim = reload(&sim, A, 11);
    let mut t = terms(&sim);
    t.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
    let score = sim.state().players().get(B).unwrap().ages.era_score;
    let settled = agree(sim, t);
    assert_eq!(
        settled.state().players().get(B).unwrap().ages.era_score,
        score + 2
    );
    let c = settled.state().cities().get(city).unwrap();
    assert_eq!(c.owner, B);
    assert_eq!(settled.state().board().owner(plot(8)), Some(B));
    assert!(!c.occupied && c.occupation_grievances.is_empty());
    assert_eq!(c.loyalty, 50);
    assert_eq!((points(&settled, B), points(&settled, C)), (5, 10));
    assert!(
        !settled
            .state()
            .units()
            .iter()
            .any(|(_, u)| u.plot == plot(8) && u.owner == A)
    );
}

#[test]
fn negotiated_peace_requires_a_complete_current_and_unique_set_before_any_mutation() {
    let (mut sim, (keep, give)) = scenario(&[MAJOR; 2], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let keep = found(w, A, 8);
        let give = found(w, B, 14);
        w.begin_war(A, B, WarCause::Formal);
        for (city, owner, prior) in [(keep, A, B), (give, B, A)] {
            w.set_city_occupied(city, true);
            w.set_city_owner_before_occupation(city, Some(prior));
            w.set_city_occupation_grievances(city, vec![(prior, 50)]);
            w.add_grievances(owner, prior, 50);
        }
        w.set_gold(A, 5000);
        w.set_turn(11);
        (keep, give)
    });
    let mut proposal = terms(&sim);
    proposal.give.gold = 10;
    let items = proposal.peace.as_mut().unwrap();
    assert_eq!(items.len(), 2);
    items
        .iter_mut()
        .find(|t| t.city == give)
        .unwrap()
        .settlement = CitySettlement::Return;
    for invalid in 0..5 {
        let mut bad = proposal.clone();
        let cities = bad.peace.as_mut().unwrap();
        match invalid {
            0 => {
                cities.pop();
            }
            1 => cities[1] = cities[0],
            2 => cities[1].city = CityId::NONE,
            3 => cities[0].occupier = C,
            _ => bad.friendship = true,
        }
        let before = sim.snapshot();
        assert!(
            sim.execute(A, Command::Deal(Offer { to: B, terms: bad }))
                .is_err()
        );
        assert_eq!(sim.state(), &before);
    }
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: proposal,
        }),
    )
    .unwrap();
    let mut state = reload(&sim, B, 12).snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_city_occupied(give, false);
    let mut stale = Simulator::from_snapshot(state);
    let before = stale.snapshot();
    assert!(stale.execute(B, Command::Deal(Accept { from: A })).is_err());
    assert_eq!(stale.state(), &before);
    let mut good = reload(&sim, B, 12);
    good.execute(B, Command::Deal(Accept { from: A })).unwrap();

    assert_eq!(good.state().players().get(A).unwrap().gold, 4000);
    assert_eq!(points(&good, B), 100);
    for city in [keep, give] {
        let city = good.state().cities().get(city).unwrap();
        assert_eq!(city.owner, A);
        assert!(!city.occupied);
    }
}

#[test]
fn taking_the_final_major_city_charges_met_observers_and_cedes_earlier_occupations() {
    let (mut sim, (city, prior, unit)) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, C, 21);
        let prior = found(w, A, 14);
        w.set_city_hp(city, 1);
        w.set_city_owner_before_occupation(prior, Some(B));
        w.set_city_occupied(prior, true);
        w.set_city_occupation_grievances(prior, vec![(C, 17)]);
        w.set_met(A, C);
        w.begin_war(A, B, WarCause::Holy);
        w.begin_war(C, B, WarCause::Formal);
        (city, prior, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    assert!(!sim.state().players().get(B).unwrap().alive);
    assert!(!sim.state().is_at_war(B, A));
    assert!(!sim.state().is_at_war(C, B));
    assert_eq!(points(&sim, C), 17);
    // The observer is at peace by the time the last-city signal fires.
    resolve(&mut sim, city, Choice::Keep);
    assert_eq!(points(&sim, C), 150 + 17);
    for id in [city, prior] {
        assert!(!sim.state().cities().get(id).unwrap().occupied);
    }
}

#[test]
fn a_final_city_state_conquest_or_raze_charges_met_observers() {
    let (mut sim, (city, u)) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, C, 21);
        w.set_city_hp(city, 1);
        w.set_met(A, C);
        w.set_met(B, C);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, u, 8);
    let mut branch = reload(&sim, A, 1);
    resolve(&mut branch, city, Choice::Raze);
    assert_eq!(points(&branch, C), 100);
    resolve(&mut sim, city, Choice::Keep);
    assert_eq!(points(&sim, C), 50);
    assert!(!sim.state().cities().get(city).unwrap().occupied);
}

fn revival(kind: PlayerKind, era: Era, already: bool) -> (Simulator, CityId) {
    let (mut sim, (city, u)) = scenario(&[MAJOR, MAJOR, kind], |w| {
        found(w, A, 2);
        found(w, B, 14);
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.set_alive(C, false);
        if already {
            w.set_revived_player_index(A, C.index(), true);
        }
        w.set_city_hp(city, 1);
        w.set_world_era(era);
        w.set_met(A, C);
        w.set_met(B, C);
        w.set_war(A, B, true);
        w.add_grievances(A, B, 40);
        w.add_grievances(A, C, 10);
        if kind == MINOR {
            w.add_envoys(B, C, 8);
        }
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, u, 8);
    resolve(&mut sim, city, Choice::Liberate);
    (reload(&sim, A, 2), city)
}

#[test]
fn restored_major_gets_its_capital_and_the_first_revival_bonus_is_not_repeatable() {
    for already in [true, false] {
        let (sim, city) = revival(MAJOR, Era::Ancient, already);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.diplomatic_favor, if already { 100 } else { 300 });
        assert!(p.revived_players.contains(C.index()));
        assert_eq!(sim.state().players().get(C).unwrap().capital, city);
        assert_eq!((points(&sim, B), points(&sim, C)), (8, 0));
    }
}

#[test]
fn restored_city_state_replaces_old_envoys_using_world_era() {
    for (era, count) in [
        (Era::Ancient, 2),
        (Era::Medieval, 3),
        (Era::Industrial, 6),
        (Era::Future, 9),
    ] {
        let (sim, city) = revival(MINOR, era, false);
        let s = sim.state();
        assert_eq!(s.players().get(A).unwrap().diplomatic_favor, 100);
        assert_eq!(s.players().get(C).unwrap().capital, city);
        assert_eq!(s.diplomacy().get(B, C).envoys_sent, 0);
        assert_eq!(s.diplomacy().get(A, C).envoys_sent, count);
        assert_eq!(s.suzerain(C), (count >= 3).then_some(A));
    }
}

#[test]
fn a_chain_of_captures_offers_distinct_founder_and_preoccupation_liberations() {
    let d = PlayerId::new(3);
    let (mut sim, (city, u)) = scenario(&[MAJOR; 4], |w| {
        found(w, A, 2);
        found(w, B, 14);
        found(w, C, 18);
        found(w, d, 22);
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.set_city_hp(city, 1);
        w.set_city_owner_before_occupation(city, Some(d));
        w.set_city_occupied(city, true);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, u, 8);
    for (choice, to) in [(Choice::Liberate, C), (Choice::LiberatePrevious, d)] {
        assert!(
            c6_sim::lifecycle::ownership::validate_disposition(sim.state(), A, city, choice)
                .is_ok()
        );
        let mut branch = reload(&sim, A, 1);
        resolve(&mut branch, city, choice);
        let restored = branch.state().cities().get(city).unwrap();
        assert_eq!(restored.owner, to);
        assert_eq!(restored.owner_before_occupation, Some(to));
        assert_eq!(restored.identity.liberator, Some(A));
        assert_eq!(
            branch.state().players().get(A).unwrap().diplomatic_favor,
            100
        );
    }
}

#[test]
fn a_returned_city_expelled_formation_preserves_reverse_arrival_order_and_links() {
    let (mut sim, city) = pending(WarCause::Formal, |_, _, _| {});
    resolve(&mut sim, city, Choice::Keep);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let guard = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == plot(8) && u.owner == A)
        .unwrap()
        .0;
    let builder = spawn(&mut w, A, UnitKind::Builder, 8);
    let ram = spawn(&mut w, A, UnitKind::BatteringRam, 8);
    w.link_escort(ram, guard);
    w.link_escort(ram, builder);
    let sim = reload(&Simulator::from_snapshot(s), A, 11);
    let mut t = terms(&sim);
    t.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
    let settled = agree(sim, t);
    let s = settled.state();
    let p = s.units().get(guard).unwrap().plot;
    assert_ne!(s.board().city_owner(p), Some(city));
    assert_eq!(
        s.escort_group(guard).members().collect::<Vec<_>>(),
        [ram, guard, builder]
    );
    for id in [ram, builder] {
        assert_eq!(s.units().get(id).unwrap().plot, p);
    }
}

#[path = "conquest/grievance_history.rs"]
mod grievance_history;

#[test]
fn computer_resolves_conquest_before_advancing() {
    for (choice, expected_owner) in [
        (Choice::Keep, Some(A)),
        (Choice::Raze, None),
        (Choice::Liberate, Some(C)),
    ] {
        let (mut sim, (target, unit)) = scenario(&[MAJOR; 3], |w| {
            w.set_computer_difficulty(A, Some(c6_rules::Difficulty::Prince));
            found(w, A, 2);
            found(w, B, 14);
            found(w, C, 20);
            if choice != Choice::Keep {
                found(w, A, 5);
            }
            let city = found(w, B, 8);
            if choice == Choice::Liberate {
                w.set_leader(A, Some(c6_rules::Leader::JohnCurtin));
                w.set_city_original_owner(city, C);
            }
            w.set_war(A, B, true);
            w.set_city_hp(city, 1);
            (city, spawn(w, A, UnitKind::Warrior, 7))
        });
        attack(&mut sim, unit, 8);
        let s = sim.state();
        assert!(s.pending_capture().is_none());
        assert_eq!(
            s.cities().get(target).map(|c| c.owner),
            expected_owner,
            "{choice:?}"
        );
        if choice == Choice::Keep {
            assert!(s.cities().get(target).unwrap().occupied);
        }
    }
}
