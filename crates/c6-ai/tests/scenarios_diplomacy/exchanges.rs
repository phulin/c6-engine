use super::{collections::venue, pacts::reload, *};
use c6_core::BuildingKind;
use c6_core::ResourceKind;
use c6_rules::{WorkKind, great_people::individuals, works::WorkId};
use c6_sim::CityOrder;
use c6_sim::diplomacy::deals::Order::{Accept, Offer};
use c6_sim::state::{
    diplomacy::{Payment, Terms},
    espionage::Spy,
    works::{Authorship, Slot, Venue, Work, WorkIdentity},
};

fn offer(to: PlayerId, give: Payment, request: Payment) -> Command {
    Command::Deal(Offer {
        to,
        terms: Terms {
            give,
            request,
            ..Default::default()
        },
    })
}
fn propose(to: PlayerId, give: Payment) -> Command {
    offer(to, give, Payment::default())
}
fn accept(from: PlayerId) -> Command {
    Command::Deal(Accept { from })
}
fn reject(s: &mut Simulator, p: PlayerId, command: Command) {
    let state = s.snapshot();
    assert!(s.execute(p, command).is_err());
    assert_eq!(s.state(), &state);
}
fn setup<T>(f: impl FnOnce(&mut WorldMut<'_>, CityId, CityId, CityId) -> T) -> (Simulator, T) {
    scenario(&[PlayerKind::Major; 3], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 17);
        let c = found(w, C, 21);
        w.set_met(A, B);
        w.set_met(A, C);
        let result = f(w, a, b, c);
        economy::reconcile_luxury_amenities(w);
        result
    })
}
fn captive(w: &mut WorldMut<'_>, owner: PlayerId, jailer: PlayerId) {
    w.recruit_spy(
        owner,
        Spy {
            captured_by: Some(jailer),
            rank: 2,
            ..Default::default()
        },
    );
}
fn slot(city: CityId, building: BuildingKind, index: u8) -> Slot {
    Slot {
        city,
        venue: Venue::Building(building),
        index,
    }
}
fn relic(w: &mut WorldMut<'_>, city: CityId, id: u8) -> WorkIdentity {
    w.insert_work(Work {
        slot: slot(city, BuildingKind::Palace, 0),
        authorship: None,
        relic: Some(id),
        artifact: None,
        kind: WorkKind::Relic,
        creator: UnitId::NONE,
        movable_on: 0,
    });
    WorkIdentity::Relic(id)
}
fn authored(w: &mut WorldMut<'_>, at: Slot, name: &str, i: u8) -> WorkIdentity {
    let person = individuals().find(|(_, p)| p.key == name).unwrap().0;
    let id = WorkId { person, ordinal: i };
    let owner = w.state().cities().get(at.city).unwrap().owner;
    w.insert_work(Work {
        slot: at,
        authorship: Some(Authorship {
            id,
            origin: owner,
            turn: 1,
        }),
        relic: None,
        artifact: None,
        kind: id.object().unwrap().kind(),
        creator: UnitId::NONE,
        movable_on: 11,
    });
    WorkIdentity::Authored(id)
}
fn city_payment(id: CityId) -> Payment {
    Payment {
        cities: vec![id],
        ..Default::default()
    }
}
fn works(ids: &[WorkIdentity]) -> Payment {
    Payment {
        works: ids.to_vec(),
        ..Default::default()
    }
}

#[test]
fn prisoner_exchange_is_bilateral_and_rechecked_before_either_side_pays() {
    let (mut sim, ()) = setup(|w, _, _, _| {
        captive(w, B, A);
        captive(w, A, B);
        captive(w, B, C);
    });
    let spies = |captives| Payment {
        captives,
        ..Default::default()
    };
    for bad in [vec![0, 0], vec![1], vec![2]] {
        reject(&mut sim, A, propose(B, spies(bad)));
    }
    reject(&mut sim, A, propose(C, spies(vec![0])));
    sim.execute(A, offer(B, spies(vec![0]), spies(vec![0])))
        .unwrap();
    let mut success = reload(&sim, B, 1);
    success.execute(B, accept(A)).unwrap();
    for p in [A, B] {
        let agent = success.state().players().get(p).unwrap().espionage.spies[0].unwrap();
        assert_eq!((agent.captured_by, agent.rank), (None, 2));
    }
    assert_eq!(
        success.state().players().get(B).unwrap().espionage.spies[1]
            .unwrap()
            .captured_by,
        Some(C)
    );
    sim.execute(
        A,
        Command::Espionage(c6_sim::espionage::Order::Release { owner: B, spy: 0 }),
    )
    .unwrap();
    reject(&mut reload(&sim, B, 1), B, accept(A));
}

#[test]
fn two_full_palaces_exchange_works_but_a_competing_offer_fails_atomically() {
    let (mut sim, (a, b, x, y)) = setup(|w, a, b, _| (a, b, relic(w, a, 1), relic(w, b, 2)));
    reject(&mut sim, A, propose(B, works(&[x])));
    reject(&mut sim, A, propose(C, works(&[x, x])));
    sim.execute(A, offer(B, works(&[x]), works(&[y]))).unwrap();
    sim.execute(A, propose(C, works(&[x]))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    for (city, id) in [(a, y), (b, x)] {
        let placed = &sim.state().cities().get(city).unwrap().works;
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].identity(), Some(id));
        assert_eq!(placed[0].slot.city, city);
    }
    reject(&mut reload(&sim, C, 1), C, accept(A));
}

// Windows 54, 1134173. Travel requested immediately after the exchange
// remains at the front without starting. TurnStartCheck uses the unset
// destination and finishes movement without sending the spy on a journey.
#[test]
fn redeemed_spy_without_movement_keeps_an_unstarted_travel_order() {
    use c6_sim::espionage::Order;
    let (mut sim, destination) = setup(|w, _, _, c| {
        w.set_computer_difficulty(A, Some(c6_rules::Difficulty::Prince));
        captive(w, A, B);
        c
    });
    sim = reload(&sim, B, 1);
    sim.execute(
        B,
        propose(
            A,
            Payment {
                captives: vec![0],
                ..Default::default()
            },
        ),
    )
    .unwrap();
    sim = reload(&sim, A, 1);
    sim.execute(A, accept(B)).unwrap();
    let agent = |sim: &Simulator| sim.state().players().get(A).unwrap().espionage.spies[0].unwrap();
    let travel = || {
        Command::Espionage(Order::Dispatch {
            spy: 0,
            city: destination,
        })
    };
    assert!(agent(&sim).moves_spent);
    sim.execute(A, travel()).unwrap();
    assert!(agent(&sim).pending_travel);
    assert!(agent(&sim).station.unwrap().assignment.is_none());
    let mut next = advance_spies(sim.snapshot(), 2);
    assert!(agent(&next).moves_spent);
    assert!(!agent(&next).pending_travel);
    assert!(agent(&next).station.is_none());
    next.execute(A, travel()).unwrap();
    let mut later = advance_spies(next.snapshot(), 3);
    assert!(!agent(&later).moves_spent);
    assert!(agent(&later).pending_travel);
    later.execute(A, travel()).unwrap();
    assert!(!agent(&later).pending_travel);
    reject(&mut later, A, travel());
}

#[test]
fn mixed_venue_uses_compatible_slots_and_art_lock_does_not_block_deals() {
    let (mut sim, (b, building, items)) = setup(|w, a, b, _| {
        let a_slots = venue(w, a, 4, "queens_bibliotheque");
        let b_slots = venue(w, b, 16, "queens_bibliotheque");
        relic(w, b, 2);
        let items = [
            authored(w, slot(a, a_slots, 4), "antonio_vivaldi", 0),
            authored(w, slot(a, a_slots, 0), "homer", 0),
            authored(w, slot(a, a_slots, 2), "donatello", 0),
        ];
        (b, b_slots, items)
    });
    sim.execute(A, propose(B, works(&items))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    for (id, i) in items.into_iter().zip([4, 0, 2]) {
        let placed = sim
            .state()
            .cities()
            .get(b)
            .unwrap()
            .works
            .iter()
            .find(|w| w.identity() == Some(id))
            .unwrap();
        assert_eq!(placed.slot, slot(b, building, i));
        assert_eq!(placed.authorship.unwrap().origin, A);
        assert_eq!(placed.movable_on, 11);
    }
}

#[test]
fn traded_city_carries_its_resources_and_works_without_spending_them_twice() {
    let (mut sim, (a, b, city, attached, other, unit)) = setup(|w, a, b, _| {
        let city = found(w, A, 9);
        let museum = venue(w, city, 10, "museum_art");
        // HasSlotsForGreatWorks reserves room for the attached work
        // before checking the separate relic against a second slot.
        venue(w, b, 16, "temple");
        let work = authored(w, slot(city, museum, 0), "donatello", 0);
        let other = relic(w, a, 4);
        let unit = spawn(w, A, c6_core::UnitKind::Warrior, 9);
        w.set_city_loyalty_q8(city, 71 * 256 + 12);
        w.set_resource(plot(9), ResourceKind::Wine);
        (a, b, city, work, other, unit)
    });
    for bad in [
        city_payment(a),
        city_payment(b),
        Payment {
            cities: vec![city, city],
            ..Default::default()
        },
        Payment {
            works: vec![attached],
            ..city_payment(city)
        },
        Payment {
            resources: vec![(ResourceKind::Wine, 1)],
            ..city_payment(city)
        },
    ] {
        reject(&mut sim, A, propose(B, bad));
    }
    let terms = Payment {
        works: vec![other],
        gold_per_turn: 1,
        ..city_payment(city)
    };
    sim.execute(A, propose(B, terms)).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    let s = sim.state();
    let acquired = s.cities().get(city).unwrap();
    assert_eq!((acquired.owner, acquired.original_owner), (B, A));
    assert_eq!(acquired.loyalty_q8(), 71 * 256 + 12);
    assert_eq!(acquired.works.len(), 1);
    assert_eq!(acquired.works[0].identity(), Some(attached));
    assert_ne!(s.units().get(unit).unwrap().plot, plot(9));
    assert_eq!(s.cities().get(b).unwrap().works[0].identity(), Some(other));
    assert_eq!(s.board().owner(plot(9)), Some(B));
    let supply = PlayerView::from_simulator(&sim, B)
        .unwrap()
        .luxury_supply(ResourceKind::Wine)
        .unwrap();
    assert_eq!((supply.domestic, supply.imported), (1, 0));
    let live = &s.diplomacy().deals()[0].terms.give;
    assert!(live.works.is_empty() && live.cities.is_empty());
    assert_eq!(live.gold_per_turn, 1);
}

#[test]
fn receiving_a_work_before_giving_away_its_host_and_damage_after_negotiation() {
    let (mut sim, (city, item)) = setup(|w, a, b, _| {
        let city = found(w, A, 9);
        venue(w, city, 10, "museum_art");
        relic(w, a, 0);
        let art = authored(w, slot(b, BuildingKind::Palace, 0), "donatello", 0);
        (city, art)
    });
    // The only art slot is in the city A gives up. The work arrives
    // there first and follows its host back to B.
    let mut branch = reload(&sim, A, 1);
    branch
        .execute(A, offer(B, city_payment(city), works(&[item])))
        .unwrap();
    branch.execute(B, accept(A)).unwrap();
    let received = branch.state().cities().get(city).unwrap();
    assert_eq!(received.owner, B);
    assert_eq!(received.works[0].identity(), Some(item));
    sim.execute(A, propose(B, city_payment(city))).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(B);
    let id = w.state().board().district(plot(10)).unwrap();
    w.damage_district_hp(id, 1);
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(B, accept(A)).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().owner, B);
}

#[test]
fn artifacts_keep_provenance_and_require_an_archaeological_slot_even_when_traded() {
    use c6_rules::Era;
    use c6_sim::state::archaeology::{Artifact, Record, Source};
    let (mut sim, (b, item, artifact)) = setup(|w, a, b, _| {
        let museum = venue(w, a, 4, "museum_artifact");
        venue(w, b, 16, "museum_artifact");
        let artifact = Artifact {
            kind: 0,
            origin: B,
            turn: 1,
            site: Record {
                plot: plot(7),
                source: Source::Battle,
                actor: B,
                era: Era::Ancient,
                opponent: Some((C, Era::Ancient)),
            },
        };
        let work = Work {
            authorship: None,
            relic: None,
            artifact: Some(artifact),
            creator: UnitId::NONE,
            kind: WorkKind::Artifact,
            slot: slot(a, museum, 0),
            movable_on: 0,
        };
        w.insert_work(work);
        w.record_archaeology_excavation(c6_sim::state::archaeology::Excavation {
            artifact,
            excavator: A,
            citizen: Some(c6_sim::state::intelligence::CitizenId(24)),
        });
        (b, work.identity().unwrap(), artifact)
    });
    reject(&mut sim, A, propose(C, works(&[item])));
    sim.execute(A, propose(B, works(&[item]))).unwrap();
    let bytes = bincode::serialize(sim.state()).unwrap();
    let sim = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    let work = sim.state().cities().get(b).unwrap().works[0];
    assert_eq!(work.artifact, Some(artifact));
    assert_eq!(sim.state().archaeology().excavations.len(), 1);
    assert_eq!(
        work.slot,
        slot(b, stock_rules().archaeology.unwrap().museum, 0)
    );
}

#[test]
fn negotiating_peace_allows_a_damaged_city_but_never_a_second_occupation_term() {
    let (sim, (ordinary, occupied)) = setup(|w, _, _, _| {
        let ordinary = found(w, A, 7);
        let occupied = found(w, B, 12);
        w.set_war(A, B, true);
        w.transfer_city(occupied, A);
        w.damage_city_hp(ordinary, 10);
        w.set_city_occupied(occupied, true);
        w.set_city_owner_before_occupation(occupied, Some(B));
        (ordinary, occupied)
    });
    let mut sim = reload(&sim, A, 12);
    let mut terms = c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).unwrap();
    assert_eq!(terms.peace.as_ref().unwrap().len(), 1);
    terms.give = city_payment(occupied);
    reject(
        &mut sim,
        A,
        Command::Deal(Offer {
            to: B,
            terms: terms.clone(),
        }),
    );
    terms.give = city_payment(ordinary);
    sim.execute(A, Command::Deal(Offer { to: B, terms }))
        .unwrap();
    let mut sim = reload(&sim, B, 12);
    sim.execute(B, accept(A)).unwrap();
    assert!(!sim.state().is_at_war(A, B));
    assert_eq!(sim.state().cities().get(ordinary).unwrap().owner, B);
    assert_eq!(sim.state().cities().get(occupied).unwrap().owner, A);
}

#[test]
fn gifts_from_a_foreign_occupier_queue_recipient_choices_without_capture_charges() {
    let (mut sim, (first, second)) = setup(|w, _, _, _| {
        w.set_met(B, C);
        let cities = [found(w, C, 7), found(w, C, 12)];
        for id in cities {
            w.transfer_city(id, A);
            w.set_city_owner_before_occupation(id, Some(C));
        }
        (cities[0], cities[1])
    });
    sim.execute(
        A,
        propose(
            B,
            Payment {
                cities: vec![first, second],
                ..Default::default()
            },
        ),
    )
    .unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    assert_eq!(sim.state().pending_capture().unwrap().city, first);
    let mut sim = reload(&sim, B, 1);
    // A direct Destroy command is accepted even for a gifted city.
    let mut destroy = reload(&sim, B, 1);
    destroy
        .execute(
            B,
            Command::City(CityOrder::ResolveCapture {
                city: first,
                disposition: Choice::Raze,
            }),
        )
        .unwrap();
    assert!(destroy.state().cities().get(first).is_none());
    assert_eq!(destroy.state().pending_capture().unwrap().city, second);
    sim.execute(
        B,
        Command::City(CityOrder::ResolveCapture {
            city: first,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().pending_capture().unwrap().city, second);
    let city = sim.state().cities().get(first).unwrap();
    assert!(!city.occupied && city.occupation_grievances.is_empty());
    assert_eq!(city.identity.gifted_from, None);
    assert_eq!(city.hp, city.max_hp);
    let mut sim = reload(&sim, B, 1);
    sim.execute(
        B,
        Command::City(CityOrder::ResolveCapture {
            city: second,
            disposition: Choice::Liberate,
        }),
    )
    .unwrap();
    let liberated = sim.state().cities().get(second).unwrap();
    assert_eq!(liberated.owner, C);
    assert_eq!(liberated.hp, liberated.max_hp / 2);
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn independent_offers_compete_for_one_receiving_slot_and_keep_rejected_assets_intact() {
    let (mut sim, (a, c, x, y)) = setup(|w, a, _, c| {
        w.set_met(B, C);
        captive(w, B, A);
        (a, c, relic(w, a, 5), relic(w, c, 6))
    });
    sim.execute(
        A,
        propose(
            B,
            Payment {
                captives: vec![0],
                ..works(&[x])
            },
        ),
    )
    .unwrap();
    let mut sim = reload(&sim, C, 1);
    sim.execute(C, propose(B, works(&[y]))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(C)).unwrap();
    reject(&mut sim, B, accept(A));
    assert_eq!(
        sim.state().players().get(B).unwrap().espionage.spies[0]
            .unwrap()
            .captured_by,
        Some(A)
    );
    assert!(sim.state().cities().get(c).unwrap().works.is_empty());
    assert_eq!(
        sim.state().cities().get(a).unwrap().works[0].identity(),
        Some(x)
    );
}

#[test]
fn a_requested_city_decision_waits_for_the_recipients_activation() {
    let (mut sim, id) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_human_difficulty(A, Some(c6_rules::Difficulty::Prince));
            found(w, A, 3);
            found(w, B, 16);
            found(w, C, 21);
            let id = found(w, C, 9);
            w.transfer_city(id, B);
            w.set_met(A, B);
            id
        },
    );
    sim.execute(A, offer(B, Default::default(), city_payment(id)))
        .unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    assert!(sim.state().pending_capture().is_none());
    assert_eq!(
        sim.state().cities().get(id).unwrap().identity.gifted_from,
        Some(B)
    );
    let mut sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    assert_eq!(sim.state().active_player(), A);
    assert_eq!(sim.state().pending_capture().unwrap().city, id);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city: id,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert!(sim.state().pending_capture().is_none());
    assert_eq!(sim.state().diplomacy().get(A, B).grievances, 0);
}

mod deal_execution;

#[test]
fn recycled_city_slots_drive_deal_validation_delivery_and_view() {
    let (mut sim, (first, last, gift)) = setup(|w, a, b, _| {
        let first = found(w, B, 8);
        let last = found(w, B, 12);
        let temple = venue(w, first, 7, "temple");
        w.transfer_city(first, C);
        w.transfer_city(first, B);
        relic(w, b, 1);
        w.add_city_building(last, temple);
        (first, last, relic(w, a, 2))
    });
    sim.execute(A, propose(B, works(&[gift]))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    let view = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(
        view.iter_work_slots()
            .skip(1)
            .map(|s| s.city)
            .collect::<Vec<_>>(),
        [first, last]
    );
    assert_eq!(view.work_tourism(first), Some(8));
    assert_eq!(view.city_tourism(last), Some(0));
    assert_eq!(
        view.own_city(first).unwrap().works[0].identity(),
        Some(gift)
    );
}

#[test]
fn joplins_third_work_follows_its_new_owner_through_a_checkpoint() {
    let (mut sim, (a, b, item)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 17);
        w.set_met(A, B);
        let item = authored(w, slot(a, BuildingKind::Palace, 0), "scott_joplin", 2);
        (a, b, item)
    });
    sim.execute(A, propose(B, works(&[item]))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    let sim = reload(&sim, B, 2);
    let state = sim.state();
    assert!(state.cities().get(a).unwrap().works.is_empty());
    let c = state.cities().get(b).unwrap();
    assert_eq!(c.works[0].identity(), Some(item));
    assert_eq!(c.works[0].authorship.unwrap().origin, A);
    let (y, t) = c6_sim::progression::works::owner_output(state, c);
    assert_eq!((y.culture, t), (400, 4));
}

#[test]
fn babylon_writing_keeps_its_origin_but_printing_follows_the_new_owner() {
    let (mut sim, (a, b, work)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 17);
        w.set_met(A, B);
        w.grant_tech(B, c6_core::TechKind::Printing);
        (
            a,
            b,
            authored(w, slot(a, BuildingKind::Palace, 0), "valmiki", 1),
        )
    });
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().work_tourism(a),
        Some(4)
    );
    sim.execute(A, propose(B, works(&[work]))).unwrap();
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, accept(A)).unwrap();
    let sim = reload(&sim, A, 2);
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().work_tourism(a),
        Some(0)
    );
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let city = v.own_city(b).unwrap();
    assert_eq!(city.works[0].identity(), Some(work));
    assert_eq!(city.works[0].authorship.unwrap().origin, A);
    let (y, t) = c6_sim::progression::works::owner_output(sim.state(), city);
    assert_eq!((y.culture, t), (400, 8));
    assert_eq!(v.city_tourism(b), Some(8));
}
