//! Seat 1 construction and exploration milestones.
use super::*;
use crate::world::spawn_unit;
use c6_state::{MomentKey, WorldMut};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_babylon_satellite_meets_korea_then_egypt() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [owner, korea, egypt] = [1, 5, 3].map(PlayerId::new);
    crate::traits::initialize(r, &mut w, owner, r.leader(Some(Leader::Hammurabi)).unwrap());
    let mut found = |seat: u32, site: u32| {
        assert!(
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == seat
                    && c["plot"] == site
                    && c["Population"]["229"].is_number())
        );
        let actor = PlayerId::new(seat);
        let p = PlotId::new(site);
        let u = spawn_unit(r, &mut w, actor, i.settler, p, None);
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, u, p, String::new())
    };
    let capital = found(1, 1358);
    found(5, 1989);
    found(3, 3075);
    // The last two missing pairs are established by serials 2032–35.
    for a in 0..8 {
        for b in a + 1..8 {
            if a != 1 || !matches!(b, 3 | 5) {
                w.set_met(PlayerId::new(a), PlayerId::new(b));
            }
        }
    }
    // Restore world-first and personal awards independently of current sight.
    for (site, first) in [(1325, 5), (1616, 1), (1680, 6), (3486, 0), (3855, 7)] {
        let wonder = w.state().board().natural_wonder(PlotId::new(site)).unwrap();
        w.remember_moment(PlayerId::new(first), MomentKey::DiscoveredWonder(wonder));
        if site == 1680 {
            w.remember_moment(owner, MomentKey::DiscoveredWonder(wonder));
        }
    }
    let scores = |w: &WorldMut<'_>| {
        [owner, korea, egypt].map(|id| w.state().players().get(id).unwrap().ages.era_score)
    };
    let [a, b, c] = scores(&w);
    w.set_turn(229);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        capital,
        ProductionItem::Project(i.earth_satellite),
    );
    assert!(w.state().diplomacy().has_met(owner, korea));
    assert!(w.state().diplomacy().has_met(owner, egypt));
    // Three wonders, one ordinary contact, all majors, satellite.
    assert_eq!(scores(&w), [a + 3 + 1 + 3 + 4, b + 3, c + 3]);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_oxford_grants_precede_flight_and_rail_connects_the_capital() {
    use c6_core::{MovementPoints, RouteTier, StockRng};
    use c6_rules::Era;
    use c6_state::{Delta, delta::ResearchCompletion};

    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(1);
    crate::traits::initialize(r, &mut w, owner, r.leader(Some(Leader::Hammurabi)).unwrap());
    let mut found = |site: u32| {
        assert!(
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == 1
                    && c["plot"] == site
                    && c["Population"]["129"].is_number())
        );
        let p = PlotId::new(site);
        let u = spawn_unit(r, &mut w, owner, i.settler, p, None);
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, u, p, String::new())
    };
    let capital = found(1358);
    found(1193);
    w.set_turn(129);
    w.set_world_era(Era::Renaissance);
    let plot = PlotId::new(1443);
    w.claim_plot_for_city(capital, plot);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 69)
        .unwrap()
        .kind;
    // A controlled pool, not the unrecorded research tree. Give Babylon
    // all earlier technologies and select Refining then Steel after the
    // two free border acquisitions. Steel is just a control.
    for t in r.techs.iter().filter(|t| t.era < Era::Modern) {
        w.player_mut(owner).unwrap().insert_tech(t.kind);
    }
    *w.gameplay_rng() = StockRng::from_seed(88);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    w.take_progress().count();
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        capital,
        ProductionItem::Wonder { kind, plot },
    );
    let events: Vec<_> = w
        .take_progress()
        .filter_map(|d| match d {
            Delta::ResearchCompleted(ResearchCompletion::Technology { player, tech })
                if player == owner =>
            {
                Some((Some(r.tech(tech).collection_index), 0))
            }
            Delta::EraScoreAwarded { player, points, .. } if player == owner => {
                Some((None, points))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        events,
        [
            (Some(68), 0),
            (None, 2),
            (Some(45), 0),
            (Some(43), 0),
            (None, 4)
        ]
    );
    assert_eq!(score(w.state()), before + 6);

    // Only the connecting placement is dated. Restore the two surviving
    // intermediate segments and leave both city centers on ordinary roads.
    w.set_turn(181);
    w.set_world_era(Era::Industrial);
    for site in [1359, 1360] {
        w.set_route(PlotId::new(site), RouteTier::Railroad);
    }
    let gap = PlotId::new(1276);
    let engineer = spawn_unit(r, &mut w, owner, i.military_engineer, gap, None);
    let charges = w.state().units().get(engineer).unwrap().charges;
    let mut p = w.player_mut(owner).unwrap();
    p.strategic_stock_mut()[i.iron.index()] = 1;
    p.strategic_stock_mut()[i.coal.index()] = 1;
    let before = score(w.state());
    let order = economy::routes::prepare(r, i, w.state(), owner, engineer).unwrap();
    order.apply(r, i, &mut w, owner);
    assert_eq!(score(w.state()), before + 3);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::RailroadConnection))
    );
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(
        (p.strategic_amount(i.iron), p.strategic_amount(i.coal)),
        (0, 0)
    );
    let unit = w.state().units().get(engineer).unwrap();
    assert_eq!(
        (unit.charges, unit.movement),
        (charges, MovementPoints::ZERO)
    );
}
