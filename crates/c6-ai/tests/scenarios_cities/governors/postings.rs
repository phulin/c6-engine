//! Governor order previews and command reports agree across a checkpoint.
use super::*;

fn view(s: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(s, A).unwrap()
}

fn issue(s: &mut Simulator, order: ProgressionOrder) {
    let mut restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(s.state()).unwrap()).unwrap(),
    );
    let command = Command::Progression(order);
    let report = s.execute(A, command.clone()).unwrap();
    assert_eq!(report, restored.execute(A, command).unwrap());
    assert_eq!(s.state(), restored.state());
}

#[test]
fn each_tree_spends_six_titles_and_a_rejected_promotion_spends_none() {
    let (mut s, _) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, C, 18);
            w.set_leader(A, Some(c6_rules::Leader::Suleiman));
            w.set_governor_titles(A, G::TITLE_LIMIT);
            w.set_governor_titles(C, 1);
        },
    );
    assert_eq!(s.state().players().get(C).unwrap().governor_titles, 0);
    for governor in G::ALL {
        assert!(view(&s).player().can_appoint_governor(governor));
        issue(&mut s, ProgressionOrder::AppointGovernor { governor });
        assert!(!view(&s).player().can_appoint_governor(governor));
        let titles: Vec<_> = P::ALL
            .iter()
            .copied()
            .filter(|p| p.governor() == governor)
            .collect();
        let last = titles[4];
        let before = s.snapshot();
        assert!(!view(&s).player().can_promote_governor(last));
        assert!(
            s.execute(
                A,
                Command::Progression(ProgressionOrder::PromoteGovernor { promotion: last })
            )
            .is_err()
        );
        assert_eq!(s.state(), &before);
        for promotion in titles {
            assert!(view(&s).player().can_promote_governor(promotion));
            issue(&mut s, ProgressionOrder::PromoteGovernor { promotion });
            assert!(!view(&s).player().can_promote_governor(promotion));
        }
        assert_eq!(view(&s).player().governor_title_count(governor), 6);
    }
    assert_eq!(view(&s).player().governor_titles, 0);
    let mut state = s.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_governor_titles(A, 20);
    assert_eq!(state.players().get(A).unwrap().governor_titles, 0);
}

#[test]
fn water_works_counts_completed_districts_including_baths_and_repeated_neighborhoods() {
    let r = stock_rules();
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
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
            let id = w.state().board().district(plot(x)).unwrap();
            w.set_district_completed(id, x != 8);
            w.set_district_pillaged(id, matches!(x, 3 | 4));
        }
        w.set_governor_titles(A, 4);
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
    assert!(!view(&s).can_assign_governor(governor, city));
    issue(&mut s, ProgressionOrder::AppointGovernor { governor });
    let assign = |city| ProgressionOrder::AssignGovernor { governor, city };
    assert_eq!(
        (view(&s).player().governor_at(foreign) == Some(governor)
            || view(&s).can_assign_governor(governor, foreign))
        .then(|| view(&s)
            .player()
            .governor_turns_remaining(governor, foreign)),
        None
    );
    assert_eq!(
        (view(&s).player().governor_at(city) == Some(governor)
            || view(&s).can_assign_governor(governor, city))
        .then(|| view(&s).player().governor_turns_remaining(governor, city)),
        Some(5)
    );
    issue(&mut s, assign(city));
    issue(
        &mut s,
        ProgressionOrder::PromoteGovernor {
            promotion: P::Aquaculture,
        },
    );
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    for _ in 0..5 {
        state.world_mut(&mut context).advance_governors(A);
    }
    let mut s = Simulator::from_snapshot(state);
    assert_eq!(totals(&s), (base_h, base_a));
    issue(
        &mut s,
        ProgressionOrder::PromoteGovernor {
            promotion: P::WaterWorks,
        },
    );
    assert_eq!(totals(&s), (base_h + 6, base_a + 2));
    issue(&mut s, assign(other));
    assert_eq!(totals(&s), (base_h, base_a));
    assert_eq!(
        (view(&s).player().governor_at(city) == Some(governor)
            || view(&s).can_assign_governor(governor, city))
        .then(|| view(&s).player().governor_turns_remaining(governor, city)),
        Some(0)
    );
    issue(&mut s, assign(city));
    assert_eq!(totals(&s), (base_h + 6, base_a + 2));
    issue(
        &mut s,
        ProgressionOrder::AppointGovernor { governor: G::Reyna },
    );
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
        state.world_mut(&mut context).advance_governors(A);
    }
    let mut s = Simulator::from_snapshot(state);
    assert_eq!(
        (view(&s).player().governor_at(city) == Some(governor)
            || view(&s).can_assign_governor(governor, city))
        .then(|| view(&s).player().governor_turns_remaining(governor, city)),
        Some(2)
    );
    issue(&mut s, assign(city));
    assert_eq!(totals(&s), (base_h, base_a));
    assert_eq!(
        (view(&s).player().governor_at(city) == Some(governor)
            || view(&s).can_assign_governor(governor, city))
        .then(|| view(&s).player().governor_turns_remaining(governor, city)),
        Some(2)
    );
}
