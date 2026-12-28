//! Governor order previews and command reports agree across a checkpoint.
use super::*;
use c6_state::governors::GovernorEvent::{self, *};

fn view(s: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(s, A).unwrap()
}

fn issue(s: &mut Simulator, order: ProgressionOrder) -> Vec<GovernorEvent> {
    let mut restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(s.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let command = Command::Progression(order);
    let report = s.execute(A, command.clone()).unwrap();
    assert_eq!(report, restored.execute(A, command).unwrap());
    assert_eq!(s.state(), restored.state());
    report
        .events
        .into_iter()
        .filter_map(|e| match e {
            GameEvent::GovernorChanged { player: A, event } => Some(event),
            _ => None,
        })
        .collect()
}

#[test]
fn each_tree_spends_six_titles_and_a_rejected_promotion_spends_none() {
    let (mut s, _) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, C, 18);
            w.player_mut(A).unwrap().set_governor_titles(42);
            w.player_mut(C).unwrap().set_governor_titles(1);
        },
    );
    assert_eq!(s.state().players().get(C).unwrap().governor_titles, 0);
    for governor in G::ALL {
        assert!(view(&s).can_appoint_governor(governor));
        assert_eq!(
            issue(&mut s, ProgressionOrder::AppointGovernor { governor }),
            [BasePromotion(governor), Appointed(governor)]
        );
        assert!(!view(&s).can_appoint_governor(governor));
        let titles: Vec<_> = P::ALL
            .iter()
            .copied()
            .filter(|p| p.governor() == governor)
            .collect();
        let last = titles[4];
        let before = s.snapshot();
        assert!(!view(&s).can_promote_governor(last));
        assert!(
            s.execute(
                A,
                Command::Progression(ProgressionOrder::PromoteGovernor { promotion: last })
            )
            .is_err()
        );
        assert_eq!(s.state(), &before);
        for promotion in titles {
            assert!(view(&s).can_promote_governor(promotion));
            assert_eq!(
                issue(&mut s, ProgressionOrder::PromoteGovernor { promotion }),
                [Promoted(promotion)]
            );
            assert!(!view(&s).can_promote_governor(promotion));
        }
        assert_eq!(view(&s).player().governor_title_count(governor), 6);
    }
    assert_eq!(view(&s).player().governor_titles, 0);
    let mut state = s.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .player_mut(A)
        .unwrap()
        .set_governor_titles(20);
    assert_eq!(state.players().get(A).unwrap().governor_titles, 6);
}

#[test]
fn water_works_counts_completed_districts_including_baths_and_repeated_neighborhoods() {
    let (r, _) = stock_rules();
    let (mut s, (city, other, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        let other = found(w, A, 12);
        let foreign = found(w, B, 19);
        for (x, key) in [
            (2, "canal"),
            (3, "dam"),
            (4, "bath"),
            (6, "neighborhood"),
            (7, "neighborhood"),
            (8, "neighborhood"),
        ] {
            let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
            w.claim_plot_for_city(city, plot(x));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
            let id = w.state().board().district(plot(x)).unwrap();
            w.edit_district(id, |d| {
                d.completed = x != 8;
                d.pillaged = matches!(x, 3 | 4);
            });
        }
        w.player_mut(A).unwrap().set_governor_titles(4);
        (city, other, foreign)
    });
    let totals = |s: &Simulator| {
        let v = view(s);
        (
            v.city_housing(city).unwrap(),
            v.city_net_amenities(city).unwrap(),
        )
    };
    let (base_h, base_a) = totals(&s);
    let governor = G::Liang;
    let assign = |city| ProgressionOrder::AssignGovernor { governor, city };
    assert_eq!(view(&s).governor_turns_remaining(governor, foreign), None);
    assert_eq!(view(&s).governor_turns_remaining(governor, city), Some(5));
    assert_eq!(
        issue(&mut s, assign(city)),
        [
            BasePromotion(governor),
            Appointed(governor),
            Assigned(governor, city)
        ]
    );
    issue(
        &mut s,
        ProgressionOrder::PromoteGovernor {
            promotion: P::Aquaculture,
        },
    );
    let mut state = s.snapshot();
    let mut log = DeltaLog::new();
    for _ in 0..5 {
        state.world_mut(&mut log).advance_governors(A);
    }
    let mut s = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(totals(&s), (base_h, base_a));
    issue(
        &mut s,
        ProgressionOrder::PromoteGovernor {
            promotion: P::WaterWorks,
        },
    );
    assert_eq!(totals(&s), (base_h + 6, base_a + 2));
    assert_eq!(
        issue(&mut s, assign(other)),
        [Removed(governor, city), Assigned(governor, other)]
    );
    assert_eq!(totals(&s), (base_h, base_a));
    assert_eq!(view(&s).governor_turns_remaining(governor, city), Some(0));
    assert_eq!(
        issue(&mut s, assign(city)),
        [
            Removed(governor, other),
            Established(governor, city),
            Assigned(governor, city)
        ]
    );
    assert_eq!(totals(&s), (base_h + 6, base_a + 2));
    issue(
        &mut s,
        ProgressionOrder::AssignGovernor {
            governor: G::Reyna,
            city,
        },
    );
    assert_eq!(totals(&s), (base_h, base_a));
    let mut state = s.snapshot();
    for _ in 0..2 {
        state.world_mut(&mut log).advance_governors(A);
    }
    let mut s = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(view(&s).governor_turns_remaining(governor, city), Some(2));
    issue(&mut s, assign(city));
    assert_eq!(totals(&s), (base_h, base_a));
    assert_eq!(view(&s).governor_turns_remaining(governor, city), Some(2));
}
