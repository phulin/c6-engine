use super::pacts::reload;
use super::*;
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
            economy::reconcile_luxury_amenities(stock_rules().0, w);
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
fn multiple_resources_and_partial_merchant_copies_expire_on_the_thirtieth_boundary() {
    let ids = stock_rules().1;
    let (mut sim, ()) = setup(|w| {
        *w.player_mut(A).unwrap().free_luxuries_mut() = vec![(ids.jeans, 2), (ids.perfume, 2)];
        w.set_resource(plot(10), ids.silk);
    });
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 1));
    sim.execute(
        A,
        offer(B, &[(ids.jeans, 1), (ids.perfume, 2)], &[(ids.silk, 1)]),
    )
    .unwrap();
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 1));
    let sim = accept(&sim, B);
    assert_eq!((lux(&sim, A), lux(&sim, B)), (2, 2));
    assert_eq!(
        supply(&sim, A, ids.jeans),
        Supply {
            domestic: 2,
            exported: 1,
            imported: 0
        }
    );
    assert_eq!(supply(&sim, A, ids.jeans).available(), 1);
    assert_eq!(supply(&sim, B, ids.perfume).imported, 2);
    assert_eq!(supply(&sim, B, ids.perfume).available(), 0);
    assert!(
        sim.validate(B, &offer(C, &[(ids.perfume, 1)], &[]))
            .is_err()
    );
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut sim = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    for t in 2..=31 {
        sim = boundary(&sim, t);
        assert_eq!(supply(&sim, B, ids.jeans).imported, i32::from(t < 31));
        assert_eq!(lux(&sim, B), if t < 31 { 2 } else { 1 });
    }
    assert_eq!(supply(&sim, A, ids.perfume).available(), 2);
    assert_eq!(supply(&sim, A, ids.silk).imported, 0);
    assert!(sim.state().diplomacy().deals().is_empty());
}

#[test]
fn proposals_recheck_both_sides_and_reject_oversubscribed_copies_atomically() {
    let ids = stock_rules().1;
    let (mut sim, ()) =
        setup(|w| *w.player_mut(A).unwrap().free_luxuries_mut() = vec![(ids.toys, 2)]);
    for invalid in [
        vec![(ids.toys, 0)],
        vec![(ids.toys, 3)],
        vec![(ids.toys, 1), (ids.toys, 2)],
        vec![(ids.iron, 1)],
        vec![(ResourceKind::NONE, 1)],
    ] {
        let before = sim.snapshot();
        assert!(sim.execute(A, offer(B, &invalid, &[])).is_err());
        assert_eq!(&before, sim.state());
    }
    sim.execute(A, offer(B, &[(ids.toys, 2)], &[])).unwrap();
    sim.execute(A, offer(C, &[(ids.toys, 1)], &[])).unwrap();
    let sim = accept(&sim, C);
    let mut sim = reload(&sim, B, 1);
    let before = sim.snapshot();
    assert!(sim.execute(B, Command::Deal(Accept { from: A })).is_err());
    assert_eq!(sim.state(), &before);
    assert_eq!(supply(&sim, A, ids.toys).available(), 1);
    assert_eq!(supply(&sim, C, ids.toys).imported, 1);
    let (mut sim, ()) = setup(|_| {});
    // XP2 lists tradable copies on both sides of the negotiating table.
    assert!(sim.execute(A, offer(B, &[], &[(ids.toys, 1)])).is_err());
}

#[test]
fn pillage_removes_new_supply_but_existing_imports_continue_until_war_or_expiration() {
    let ids = stock_rules().1;
    let (mut sim, raider) = setup(|w| {
        w.set_resource(plot(4), ids.diamonds);
        w.set_improvement(plot(4), ids.mine);
        w.set_war(C, A, true);
        spawn(w, C, ids.warrior, 4)
    });
    assert_eq!(lux(&sim, A), 1);
    sim.execute(A, offer(B, &[(ids.diamonds, 1)], &[])).unwrap();
    let mut sim = reload(&accept(&sim, B), C, 2);
    sim.execute(C, Command::Combat(CombatOrder::Pillage { unit: raider }))
        .unwrap();
    assert_eq!(
        supply(&sim, A, ids.diamonds),
        Supply {
            domestic: 0,
            exported: 1,
            imported: 0
        }
    );
    assert_eq!(supply(&sim, A, ids.diamonds).available(), 0);
    assert_eq!((lux(&sim, A), lux(&sim, B)), (0, 1));
    let mut war = reload(&sim, A, 3);
    war.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(supply(&war, B, ids.diamonds).imported, 1);
    assert_eq!(lux(&war, B), 1);
    war.execute(A, Command::ForceEndTurn).unwrap();
    for end in [war, boundary(&sim, 31)] {
        assert_eq!(supply(&end, A, ids.diamonds), Supply::default());
        assert_eq!((lux(&end, A), lux(&end, B)), (0, 0));
    }
}

#[test]
fn city_state_gifts_follow_the_patron_and_cannot_be_sold_or_stacked() {
    let ids = stock_rules().1;
    let (mut sim, ()) = setup(|w| {
        w.set_resource(plot(15), ids.diamonds);
        w.set_resource(plot(16), ids.diamonds);
        w.set_improvement(plot(16), ids.mine);
        for id in [A, B] {
            w.add_envoys(id, D, 2);
            w.player_mut(id).unwrap().set_envoys_available(2);
        }
        *w.player_mut(B).unwrap().free_luxuries_mut() = vec![(ids.diamonds, 1)];
    });
    assert_eq!(supply(&sim, A, ids.diamonds).imported, 0);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(supply(&sim, A, ids.diamonds).imported, 2);
    assert_eq!((lux(&sim, A), lux(&sim, D)), (1, 1));
    assert!(sim.execute(A, offer(C, &[(ids.diamonds, 1)], &[])).is_err());
    let mut sim = reload(&sim, B, 2);
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(lux(&sim, A), 0);
    assert_eq!(supply(&sim, B, ids.diamonds).imported, 0);
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(supply(&sim, B, ids.diamonds).imported, 2);
    assert_eq!(supply(&sim, B, ids.diamonds).available(), 1);
    assert_eq!(lux(&sim, B), 1);
}

#[test]
fn only_operating_districts_and_valid_improvements_connect_luxuries() {
    let ids = stock_rules().1;
    for (completed, pillaged) in [(false, false), (true, true), (true, false)] {
        let (sim, ()) = setup(|w| {
            let city = w.state().players().get(A).unwrap().capital;
            for x in [2, 4] {
                w.set_resource(plot(x), ids.wine);
            }
            w.set_improvement(plot(2), ids.mine);
            w.insert_district(c6_sim::state::District {
                id: c6_core::DistrictId::NONE,
                city,
                kind: ids.campus,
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
        assert_eq!(supply(&sim, A, ids.wine).domestic, i32::from(active));
        assert_eq!(lux(&sim, A), i16::from(active));
        assert_eq!(
            sim.validate(A, &offer(B, &[(ids.wine, 1)], &[])).is_ok(),
            active
        );
    }
}
