//! Seat 1 launches the world's first satellite on T229.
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
