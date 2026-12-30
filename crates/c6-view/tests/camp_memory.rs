use c6_core::{PlayerId, PlotId};
use c6_rules::{Terrain, stock_rules};
use c6_sim::state::{Board, GameState, Player, PlayerKind};
use c6_sim::{SimRuntime, visibility};
use c6_view::PlayerView;

#[test]
fn camp_memory_is_separate_from_live_sight() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        100,
        Board::new(8, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let plot = PlotId::new(31);
    let mut w = s.world_mut(&mut context);
    let major = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        64,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    w.place_camp(plot, 1);
    let check = |s: &GameState, known, visible| {
        let rt = SimRuntime::rebuild(s);
        let view = PlayerView::new(c6_sim::World::from_parts(r, s, &rt), major).unwrap();
        assert_eq!(
            if view.is_visible(plot) {
                view.is_visible_camp(plot)
            } else {
                view.remembered_plot(plot)
                    .is_some_and(c6_sim::state::RememberedPlot::has_camp)
            },
            known
        );
        assert_eq!(view.is_visible_camp(plot), visible);
    };
    check(w.state(), false, false);
    let memory = visibility::snapshot_plot_for_player(r, w.state(), major, plot);
    w.remember_plot(major, plot, memory);
    check(w.state(), true, false);
    w.update_player_sight(major, |p, _, _| {
        p.visible.insert(plot.index());
    });
    check(w.state(), true, true);
    w.update_player_sight(major, |p, _, _| p.visible.clear());
    w.remove_camp(plot);
    check(w.state(), true, false);
    w.update_player_sight(major, |p, _, _| {
        p.visible.insert(plot.index());
    });
    check(w.state(), false, false);
}
