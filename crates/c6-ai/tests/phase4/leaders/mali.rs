use super::*;
use c6_core::ImprovementKind;

#[test]
fn mine_yield_uses_its_owner_even_for_a_foreign_observer() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::MansaMusa));
        let mali = found(w, A, 3);
        let other = found(w, B, 8);
        // Desert hill as at GOTM 226 plot 2887, evaluated without upgrades.
        let p = plot(5);
        w.set_terrain(p, Terrain::Desert, true);
        w.set_improvement(p, ImprovementKind::Mine);
        let output = |s: &GameState, viewer| {
            let y = economy::plot_yields(r, s, p, viewer);
            (y.production, y.gold)
        };
        assert_eq!(output(w.state(), Some(A)), (200, 0));
        w.claim_plot_for_city(mali, p);
        assert_eq!(output(w.state(), Some(B)), (100, 400));
        assert_eq!(output(w.state(), None), (100, 400));
        w.transfer_territory(other, p);
        assert_eq!(output(w.state(), Some(A)), (200, 0));
    });
}

#[test]
fn border_preview_scores_neutral_mine_before_malis_trait_applies() {
    scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::MansaMusa));
        let city = found(w, A, 6);
        // Equal distance and improvement discount. A neutral farm's three
        // food beats the mine's two production. Counting the four gold
        // that Mali would gain after acquisition would reverse the result.
        w.set_improvement(plot(4), ImprovementKind::Farm);
        w.set_terrain(plot(8), Terrain::Desert, true);
        w.set_improvement(plot(8), ImprovementKind::Mine);
        economy::settle_city_activation(w, city);
        assert_eq!(
            w.state().cities().get(city).unwrap().next_culture_plot,
            Some(plot(4))
        );
    });
}
