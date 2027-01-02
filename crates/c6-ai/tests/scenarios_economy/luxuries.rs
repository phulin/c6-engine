use super::pacts::reload;
use super::*;
use c6_core::ImprovementKind;
use c6_core::ResourceKind;
use c6_sim::diplomacy::deals::Order::{Accept, Offer};
use c6_sim::economy::luxuries::Supply;
use c6_sim::state::diplomacy::{Payment, Terms};
use c6_sim::{CombatOrder, DiplomacyOrder};
const D: PlayerId = PlayerId::new(3);

fn setup<T>(add: impl FnOnce(&mut WorldMut<'_>) -> T) -> (Simulator, T) {
    scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
        ],
        |w| {
            for (id, x) in [(A, 3), (B, 10), (C, 20), (D, 15)] {
                found(w, id, x);
            }
            for (a, b) in [(A, B), (A, C), (B, C), (A, D), (B, D)] {
                w.set_met(a, b);
            }
            let out = add(w);
            economy::reconcile_luxury_amenities(w);
            out
        },
    )
}
fn offer(to: PlayerId, give: &[(ResourceKind, u16)], take: &[(ResourceKind, u16)]) -> Command {
    let payment = |v: &[(ResourceKind, u16)]| Payment {
        resources: v.to_vec(),
        ..Default::default()
    };
    Command::Deal(Offer {
        to,
        terms: Terms {
            give: payment(give),
            request: payment(take),
            ..Default::default()
        },
    })
}
fn accept(sim: &Simulator, recipient: PlayerId) -> Simulator {
    let mut sim = reload(sim, recipient, sim.state().turn());
    sim.execute(recipient, Command::Deal(Accept { from: A }))
        .unwrap();
    sim
}
fn supply(sim: &Simulator, id: PlayerId, k: ResourceKind) -> Supply {
    PlayerView::from_simulator(sim, id)
        .unwrap()
        .luxury_supply(k)
        .unwrap()
}
fn lux(sim: &Simulator, id: PlayerId) -> i16 {
    let s = sim.state();
    s.cities()
        .get(s.players().get(id).unwrap().capital)
        .unwrap()
        .luxury_amenities
}
fn boundary(sim: &Simulator, turn: u32) -> Simulator {
    let mut sim = reload(sim, D, turn - 1);
    sim.execute(D, Command::EndTurn).unwrap();
    assert_eq!(sim.state().turn(), turn);
    sim
}
#[test]
fn losing_a_city_on_a_duplicate_luxury_does_not_immediately_free_its_allocation() {
    scenario(&[PlayerKind::Major, PlayerKind::Major], |w| {
        let capital = found(w, A, 1);
        for x in [5, 9, 13] {
            let city = found(w, A, x);
            w.set_city_population(city, 6);
        }
        let lost = found(w, A, 17);
        w.set_city_population(lost, 6);
        found(w, B, 21);
        for x in [5, 17] {
            w.set_resource(plot(x), ResourceKind::Silk);
        }
        economy::reconcile_luxury_amenities(w);
        let received = |w: &WorldMut<'_>| w.state().cities().get(capital).unwrap().luxury_amenities;
        assert_eq!(received(w), 0);
        w.begin_city_replacement(lost, B);
        let allocated = &w.state().players().get(A).unwrap().allocation_resources;
        assert_eq!(
            allocated
                .iter()
                .find(|r| r.kind == ResourceKind::Silk)
                .unwrap()
                .owned,
            1
        );
        assert_eq!(received(w), 0);
        economy::reconcile_luxury_amenities(w);
        assert_eq!(received(w), 1);
    });
}

#[test]
fn multiple_resources_and_partial_merchant_copies_expire_on_the_thirtieth_boundary() {
    let (mut sim, ()) = setup(|w| {
        w.set_free_luxuries(
            A,
            vec![(ResourceKind::Jeans, 2), (ResourceKind::Perfume, 2)],
        );
        w.set_resource(plot(10), ResourceKind::Silk);
    });
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 1));
    sim.execute(
        A,
        offer(
            B,
            &[(ResourceKind::Jeans, 1), (ResourceKind::Perfume, 2)],
            &[(ResourceKind::Silk, 1)],
        ),
    )
    .unwrap();
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 1));
    let sim = accept(&sim, B);
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 2));
    assert_eq!(
        supply(&sim, A, ResourceKind::Jeans),
        Supply {
            domestic: 2,
            exported: 1,
            imported: 0
        }
    );
    assert_eq!(supply(&sim, A, ResourceKind::Jeans).available(), 1);
    assert_eq!(supply(&sim, B, ResourceKind::Perfume).imported, 2);
    assert_eq!(supply(&sim, B, ResourceKind::Perfume).available(), 0);
    assert!(
        sim.validate(B, &offer(C, &[(ResourceKind::Perfume, 1)], &[]))
            .is_err()
    );
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    for t in 2..=31 {
        sim = boundary(&sim, t);
        assert_eq!(
            supply(&sim, B, ResourceKind::Jeans).imported,
            i32::from(t < 31)
        );
        assert_eq!(lux(&sim, B), if t < 31 { 2 } else { 1 });
    }
    assert_eq!(supply(&sim, A, ResourceKind::Perfume).available(), 2);
    assert_eq!(supply(&sim, A, ResourceKind::Silk).imported, 0);
    assert!(sim.state().diplomacy().deals().is_empty());
}

#[test]
fn proposals_recheck_both_sides_and_reject_oversubscribed_copies_atomically() {
    let (mut sim, ()) = setup(|w| w.set_free_luxuries(A, vec![(ResourceKind::Toys, 2)]));
    for invalid in [
        vec![(ResourceKind::Toys, 0)],
        vec![(ResourceKind::Toys, 3)],
        vec![(ResourceKind::Toys, 1), (ResourceKind::Toys, 2)],
        vec![(ResourceKind::Iron, 1)],
        vec![(ResourceKind::NONE, 1)],
    ] {
        let before = sim.snapshot();
        assert!(sim.execute(A, offer(B, &invalid, &[])).is_err());
        assert_eq!(&before, sim.state());
    }
    sim.execute(A, offer(B, &[(ResourceKind::Toys, 2)], &[]))
        .unwrap();
    sim.execute(A, offer(C, &[(ResourceKind::Toys, 1)], &[]))
        .unwrap();
    let sim = accept(&sim, C);
    let mut sim = reload(&sim, B, 1);
    let before = sim.snapshot();
    assert!(sim.execute(B, Command::Deal(Accept { from: A })).is_err());
    assert_eq!(sim.state(), &before);
    assert_eq!(supply(&sim, A, ResourceKind::Toys).available(), 1);
    assert_eq!(supply(&sim, C, ResourceKind::Toys).imported, 1);
    let (mut sim, ()) = setup(|_| {});
    // XP2 lists tradable copies on both sides of the negotiating table.
    assert!(
        sim.execute(A, offer(B, &[], &[(ResourceKind::Toys, 1)]))
            .is_err()
    );
}

#[test]
fn pillage_removes_new_supply_but_existing_imports_continue_until_war_or_expiration() {
    let (mut sim, raider) = setup(|w| {
        w.set_resource(plot(4), ResourceKind::Diamonds);
        w.set_improvement(plot(4), ImprovementKind::Mine);
        w.set_war(C, A, true);
        spawn(w, C, c6_core::UnitKind::Warrior, 4)
    });
    assert_eq!(lux(&sim, A), 1);
    sim.execute(A, offer(B, &[(ResourceKind::Diamonds, 1)], &[]))
        .unwrap();
    let mut sim = reload(&accept(&sim, B), C, 2);
    sim.execute(C, Command::Combat(CombatOrder::Pillage { unit: raider }))
        .unwrap();
    assert_eq!(
        supply(&sim, A, ResourceKind::Diamonds),
        Supply {
            domestic: 0,
            exported: 1,
            imported: 0
        }
    );
    assert_eq!(supply(&sim, A, ResourceKind::Diamonds).available(), 0);
    assert_eq!((lux(&sim, A), lux(&sim, B)), (0, 1));
    let mut war = reload(&sim, A, 3);
    war.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(supply(&war, B, ResourceKind::Diamonds).imported, 1);
    assert_eq!(lux(&war, B), 1);
    war.execute(A, Command::ForceEndTurn).unwrap();
    for end in [war, boundary(&sim, 31)] {
        assert_eq!(supply(&end, A, ResourceKind::Diamonds), Supply::default());
        assert_eq!((lux(&end, A), lux(&end, B)), (0, 0));
    }
}

#[test]
fn district_quest_ranks_cities_with_entertainment_before_republic_amenities() {
    use c6_sim::state::{
        ProductionItem,
        quests::{Assignment, Quest},
    };
    for (kind, expected) in [
        (DistrictKind::WaterEntertainmentComplex, 0),
        (DistrictKind::Government, 1),
    ] {
        scenario(&[PlayerKind::Major, PlayerKind::CityState], |w| {
            let [capital, host, _, _, last] = [1, 5, 9, 13, 17].map(|x| found(w, A, x));
            w.set_city_population(capital, 9);
            found(w, B, 21);
            w.set_resource(plot(21), ResourceKind::Diamonds);
            w.set_government(A, GovernmentKind::ClassicalRepublic);
            w.set_met(A, B);
            w.add_envoys(A, B, 2);
            w.assign_quest(Assignment {
                actor: A,
                minor: B,
                objective: Quest::ZoneDistrict(kind),
            });
            if kind == DistrictKind::WaterEntertainmentComplex {
                w.set_terrain(plot(6), Terrain::Coast, false);
            }
            // The quest's third envoy imports one luxury for five cities.
            // Only direct entertainment breaks the tie with the last city.
            economy::complete_item(
                w,
                host,
                ProductionItem::District {
                    kind,
                    plot: plot(6),
                },
            );
            assert_eq!(w.state().suzerain(B), Some(A));
            let luxury = |id| w.state().cities().get(id).unwrap().luxury_amenities;
            assert_eq!(
                (luxury(host), luxury(last)),
                (expected, 1 - expected),
                "{kind:?}"
            );
        });
    }
}

#[test]
fn city_state_gifts_follow_the_patron_and_cannot_be_sold_or_stacked() {
    let (mut sim, ()) = setup(|w| {
        w.set_resource(plot(15), ResourceKind::Diamonds);
        w.set_resource(plot(16), ResourceKind::Diamonds);
        w.set_improvement(plot(16), ImprovementKind::Mine);
        for id in [A, B] {
            w.add_envoys(id, D, 2);
            w.set_envoys_available(id, 2);
        }
        w.set_free_luxuries(B, vec![(ResourceKind::Diamonds, 1)]);
    });
    assert_eq!(supply(&sim, A, ResourceKind::Diamonds).imported, 0);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(supply(&sim, A, ResourceKind::Diamonds).imported, 2);
    assert_eq!((lux(&sim, A), lux(&sim, D)), (1, 1));
    assert!(
        sim.execute(A, offer(C, &[(ResourceKind::Diamonds, 1)], &[]))
            .is_err()
    );
    let mut sim = reload(&sim, B, 2);
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(lux(&sim, A), 0);
    assert_eq!(supply(&sim, B, ResourceKind::Diamonds).imported, 0);
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(supply(&sim, B, ResourceKind::Diamonds).imported, 2);
    assert_eq!(supply(&sim, B, ResourceKind::Diamonds).available(), 1);
    assert_eq!(lux(&sim, B), 1);
}

#[test]
fn only_operating_districts_and_valid_improvements_connect_luxuries() {
    for (completed, pillaged) in [(false, false), (true, true), (true, false)] {
        let (sim, ()) = setup(|w| {
            let city = w.state().players().get(A).unwrap().capital;
            for x in [2, 4] {
                w.set_resource(plot(x), ResourceKind::Wine);
            }
            w.set_improvement(plot(2), ImprovementKind::Mine);
            w.insert_district(c6_sim::state::District {
                id: c6_core::DistrictId::NONE,
                city,
                kind: c6_core::DistrictKind::Campus,
                plot: plot(4),
                completed,
                pillaged,
                hp: 0,
                max_hp: 0,
                outer_hp: 0,
                outer_max_hp: 0,
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
            });
        });
        let active = completed && !pillaged;
        assert_eq!(
            supply(&sim, A, ResourceKind::Wine).domestic,
            i32::from(active)
        );
        assert_eq!(lux(&sim, A), i16::from(active));
        assert_eq!(
            sim.validate(A, &offer(B, &[(ResourceKind::Wine, 1)], &[]))
                .is_ok(),
            active
        );
    }
}
