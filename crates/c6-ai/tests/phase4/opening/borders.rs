use super::*;

fn activate(w: &mut WorldMut<'_>, city: CityId) {
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(stock_rules().0, w, &rt, city);
}

#[test]
fn wonder_annexation_draws_in_axial_order_without_spending_culture_and_does_not_repeat_on_transfer()
{
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 10);
        found(w, B, 20);
        w.edit_city(city, |c| {
            c.culture_stored = 777;
            c.next_culture_plot = Some(plot(8));
        });
        // The unrevealed strategic deposit must not break a twelve-way tie.
        w.set_resource(plot(12), ids.iron);
        let mut ring = vec![80, 105, 129, 57, 130, 33, 131, 34, 108, 35, 60, 84];
        let mut rng = w.state().rng().gameplay;
        let first = ring.remove(rng.draw_index(12));
        let second = ring[rng.draw_index(11)];
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            c6_state::ProductionItem::Wonder {
                kind: ids.pyramids,
                plot: plot(11),
            },
        );
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.territory[7..], [PlotId::new(first), PlotId::new(second)]);
        assert_eq!(
            (
                c.next_culture_plot,
                c.culture_stored,
                c.culture_border_count,
                c.plots_acquired
            ),
            (None, 777, 0, 8)
        );
        assert_eq!(w.state().rng().gameplay, rng);
        w.transfer_city(city, B);
        assert_eq!(w.state().cities().get(city).unwrap().plots_acquired, 8);
        assert_eq!(w.state().rng().gameplay, rng);
    });
}

#[test]
fn culture_previews_redraw_after_a_rival_claim_and_clear_on_own_purchase() {
    let (_, ids) = stock_rules();
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 10);
        let other = found(w, B, 14);
        w.player_mut(A).unwrap().set_gold(100000);
        w.set_resource(plot(12), ids.wheat);
        let mut rng = w.state().rng().gameplay;
        activate(w, city);
        rng.below(1);
        assert_eq!(w.state().rng().gameplay, rng);
        assert_eq!(
            w.state().cities().get(city).unwrap().next_culture_plot,
            Some(plot(12))
        );
        (city, other)
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.transfer_territory(other, plot(12));
    assert_eq!(
        w.state().cities().get(city).unwrap().next_culture_plot,
        Some(plot(12))
    );
    w.edit_city(city, |c| c.culture_stored = 1000);
    let calls = w.state().rng().gameplay.call_count();
    activate(&mut w, city);
    assert_eq!(w.state().rng().gameplay.call_count(), calls + 2);
    assert_eq!(w.state().board().city_owner(plot(12)), Some(other));
    assert_eq!(
        w.state().cities().get(city).unwrap().culture_border_count,
        1
    );
    sim.execute(
        A,
        Command::City(c6_sim::CityOrder::PurchasePlot {
            city,
            plot: plot(8),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().next_culture_plot,
        None
    );
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.edit_city(city, |c| c.culture_stored = 1000);
    let calls = w.state().rng().gameplay.call_count();
    activate(&mut w, city);
    assert_eq!(w.state().rng().gameplay.call_count(), calls + 2);
    assert_eq!(w.state().board().city_owner(plot(12)), Some(city));
}

#[test]
fn pending_annexation_survives_capture_and_reload_and_only_redraws_after_expansion() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 10);
        found(w, B, 20);
        activate(w, city);
        let preview = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .next_culture_plot
            .unwrap();
        w.transfer_city(city, B);
        w.edit_city(city, |c| c.culture_stored = 1000);
        assert_eq!(
            w.state().cities().get(city).unwrap().next_culture_plot,
            Some(preview)
        );
        city
    });
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let calls = state.rng().gameplay.call_count();
    let preview = state.cities().get(city).unwrap().next_culture_plot.unwrap();
    activate(&mut state.world_mut(&mut DeltaLog::new()), city);
    assert_eq!(state.rng().gameplay.call_count(), calls + 1);
    assert_eq!(state.board().owner(preview), Some(B));
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for i in 0..192 {
        let p = PlotId::new(i);
        if w.state().board().owner(p).is_none() {
            w.claim_plot_for_city(city, p);
        }
    }
    w.edit_city(city, |c| c.culture_stored = 10000);
    activate(&mut w, city);
    assert_eq!(state.rng().gameplay.call_count(), calls + 1);
    assert_eq!(state.cities().get(city).unwrap().next_culture_plot, None);
    assert_eq!(state.cities().get(city).unwrap().culture_border_count, 1);
}

#[test]
fn minor_expansion_follows_the_largest_delegation_without_refunding_lost_land() {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let rival = found(w, A, 2);
            found(w, B, 20);
            for id in [A, B] {
                w.set_met(id, C);
                w.player_mut(id).unwrap().set_envoys_available(10);
                w.add_envoys(id, C, 3);
            }
            let city = found(w, C, 10);
            let get = |s: &GameState| s.cities().get(city).unwrap().plots_acquired;
            assert_eq!(get(w.state()), 8);
            w.edit_city(city, |c| c.culture_stored = 4000);
            let calls = w.state().rng().gameplay.call_count();
            activate(w, city);
            assert_eq!(w.state().rng().gameplay.call_count(), calls + 1);
            assert_eq!(w.state().cities().get(city).unwrap().culture_stored, 4000);
            assert_eq!(get(w.state()), 8);
            let lost = w.state().cities().get(city).unwrap().territory[7];
            w.transfer_territory(rival, lost);
            let send =
                |w: &mut WorldMut<'_>, actor| c6_sim::diplomacy::apply_send_envoy(w, actor, C);
            send(w, A);
            assert_eq!(get(w.state()), 9);
            assert_eq!(
                w.state().cities().get(city).unwrap().next_culture_plot,
                None
            );
            send(w, B);
            assert_eq!(get(w.state()), 9);
            assert_eq!(w.state().suzerain(C), None);
            w.remove_envoys(A, C, 4);
            send(w, A);
            assert_eq!(get(w.state()), 9);
            send(w, B);
            assert_eq!(get(w.state()), 10);
            assert_eq!(w.state().cities().get(city).unwrap().territory.len(), 10);
            assert_eq!(w.state().board().city_owner(lost), Some(rival));
        },
    );
}
