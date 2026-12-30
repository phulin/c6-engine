use super::*;
use c6_core::{ImprovementKind, ResourceKind};

fn activate(w: &mut WorldMut<'_>, city: CityId) {
    economy::settle_city_activation(w, city);
}

#[test]
fn wonder_annexation_draws_in_axial_order_without_spending_culture_and_does_not_repeat_on_transfer()
{
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 10);
        found(w, B, 20);
        w.edit_city(city, |c| {
            c.culture_stored = 777;
            c.next_culture_plot = Some(plot(8));
        });
        // The unrevealed strategic deposit must not break a twelve-way tie.
        w.set_resource(plot(12), ResourceKind::Iron);
        let mut ring = vec![80, 105, 129, 57, 130, 33, 131, 34, 108, 35, 60, 84];
        let mut rng = w.state().rng().gameplay;
        let first = ring.remove(rng.draw_index(12));
        let second = ring[rng.draw_index(11)];
        economy::complete_item(
            w,
            city,
            c6_sim::state::ProductionItem::Wonder {
                kind: c6_core::WonderKind::Pyramids,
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
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 10);
        let other = found(w, B, 14);
        w.edit_player(A, |player| player.set_gold(100000));
        w.set_resource(plot(12), ResourceKind::Wheat);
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
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
    let mut w = state.world_mut(&mut context);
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
    activate(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()), city);
    assert_eq!(state.rng().gameplay.call_count(), calls + 1);
    assert_eq!(state.board().owner(preview), Some(B));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
fn minor_expansion_follows_the_largest_delegation_and_replaces_land_taken_by_another_city() {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let rival = found(w, A, 2);
            found(w, B, 20);
            for id in [A, B] {
                w.set_met(id, C);
                w.edit_player(id, |player| player.set_envoys_available(10));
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
            assert_eq!(get(w.state()), 7);
            let before = w.state().rng().gameplay.call_count();
            let send =
                |w: &mut WorldMut<'_>, actor| c6_sim::diplomacy::apply_send_envoy(w, actor, C);
            send(w, A);
            assert_eq!(w.state().rng().gameplay.call_count(), before + 2);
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
            assert_eq!(w.state().cities().get(city).unwrap().territory.len(), 11);
            assert_eq!(w.state().board().city_owner(lost), Some(rival));
        },
    );
}

#[test]
fn a_third_ring_purchase_can_use_a_sister_city_border_then_swap_back() {
    let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 3);
        let b = found(w, A, 8);
        found(w, B, 18);
        w.edit_player(A, |player| player.set_gold(7500));
        (a, b)
    });
    let tile = plot(6);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        !c6_sim::economy::purchasable_plots(sim.rules(), sim.state(), A, a)
            .filter(|&plot| view.is_visible(plot))
            .any(|p| p == tile)
    );
    assert!(
        c6_sim::economy::purchasable_plots(sim.rules(), sim.state(), A, b)
            .filter(|&plot| view.is_visible(plot))
            .any(|p| p == tile)
    );
    assert_eq!(
        view.is_visible(tile)
            .then(|| c6_sim::economy::plot_purchase_cost(sim.rules(), sim.state(), A, a, tile))
            .flatten(),
        Some(7500)
    );
    assert_eq!(
        view.is_visible(tile)
            .then(|| c6_sim::economy::plot_purchase_cost(sim.rules(), sim.state(), A, b, tile))
            .flatten(),
        Some(5000)
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .own_city(a)
            .and_then(|_| c6_sim::economy::border_turns(sim.rules(), sim.state(), a)),
        None
    );
    assert!(
        view.own_city(a)
            .and_then(|_| c6_sim::economy::border_turns(sim.rules(), sim.state(), a))
            .is_some()
    );
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city: a,
            plot: tile,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
    assert_eq!(sim.state().cities().get(a).unwrap().plots_acquired, 7);
    sim.execute(
        A,
        Command::City(CityOrder::SwapTileOwner {
            city: b,
            plot: tile,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().cities().get(a).unwrap().plots_acquired, 6);
    assert_eq!(sim.state().cities().get(b).unwrap().plots_acquired, 7);
    assert_eq!(sim.state().board().city_owner(tile), Some(b));
}

#[test]
fn border_control_restores_a_stolen_pillaged_mine_without_mining() {
    use c6_sim::state::congress::{Resolution, Target};
    scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 6);
        let tile = plot(4);
        w.claim_plot_for_city(b, tile);
        w.set_terrain(tile, Terrain::Grassland, true);
        w.set_improvement(tile, ImprovementKind::Mine);
        w.set_improvement_pillaged(tile, true);
        assert!(
            !w.state()
                .players()
                .get(A)
                .unwrap()
                .has_tech(c6_core::TechKind::Mining)
        );
        w.edit_congress(|congress| {
            congress.resolutions.push(Resolution {
                target: Target::Borders(A),
                support: true,
            })
        });
        economy::complete_item(
            w,
            a,
            c6_sim::state::ProductionItem::District {
                kind: c6_core::DistrictKind::Campus,
                plot: plot(3),
            },
        );
        let map = w.state().board();
        assert_eq!(map.city_owner(tile), Some(a));
        assert_eq!(map.improvement(tile), Some(ImprovementKind::Mine));
        assert_eq!(map.improvement_owner(tile), Some(A));
        assert!(map.is_improvement_pillaged(tile));
        assert_eq!(w.state().cities().get(b).unwrap().plots_acquired, 6);
        assert_eq!(
            w.state().diplomacy().get(A, B).history.tiles_culture_bombed,
            1
        );
    });
}

#[test]
fn enclosed_city_cannot_start_a_purchase_from_a_sister_city_border() {
    let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 3);
        let b = found(w, A, 8);
        let other = found(w, B, 18);
        let ring: Vec<_> = w
            .state()
            .board()
            .geometry()
            .city_plots(plot(3))
            .filter(|&p| w.state().board().geometry().distance(plot(3), p) == 2)
            .collect();
        for p in ring {
            w.claim_plot_for_city(if p == plot(5) { b } else { other }, p);
        }
        w.edit_player(A, |player| player.set_gold(7500));
        (a, b)
    });
    let tile = plot(6);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.is_visible(tile)
            .then(|| c6_sim::economy::plot_purchase_cost(sim.rules(), sim.state(), A, a, tile))
            .flatten(),
        Some(7500)
    );
    assert_eq!(
        c6_sim::economy::purchasable_plots(sim.rules(), sim.state(), A, a)
            .filter(|&plot| view.is_visible(plot))
            .count(),
        0
    );
    assert!(
        c6_sim::economy::purchasable_plots(sim.rules(), sim.state(), A, b)
            .filter(|&plot| view.is_visible(plot))
            .any(|p| p == tile)
    );
    let buy = |city| Command::City(CityOrder::PurchasePlot { city, plot: tile });
    assert!(sim.execute(A, buy(a)).is_err());
    assert_eq!(sim.state().players().get(A).unwrap().gold, 7500);
    sim.execute(A, buy(b)).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, 2500);
}
