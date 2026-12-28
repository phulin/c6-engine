use super::*;
use crate::economy::{construction::improvement_site, district_adjacency_yields};
use c6_core::{PlayerId, ResourceKind, UnitId};
use c6_rules::{Leader, disasters::Severity, stock_rules};
use c6_state::{Board, DeltaLog, Player, PlayerKind};

fn add_player(w: &mut WorldMut<'_>) -> PlayerId {
    let (r, ids) = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        84 * 54,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ))
}
fn remember(w: &mut WorldMut<'_>, actor: PlayerId, site: PlotId) {
    let m = crate::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), actor, site);
    w.update_player_sight(actor, |p, _, _| {
        p.discovered.insert(site.index());
        p.remembered[site.index()] = m;
    });
}
#[test]
fn research_changes_only_the_researchers_explored_resource_layer() {
    let (r, ids) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(84, 54, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [actor, other] = [(); 2].map(|_| add_player(&mut w));
    let site = PlotId::new(1106);
    let hidden = PlotId::new(1804);
    for p in [site, hidden] {
        w.set_resource(p, ids.uranium);
    }
    for p in [actor, other] {
        remember(&mut w, p, site);
    }
    let mut expected = w.state().players().get(actor).unwrap().remembered[site.index()];
    assert_eq!(expected.resource, ResourceKind::NONE);
    let unexplored = w.state().players().get(actor).unwrap().remembered[hidden.index()];
    w.set_terrain(site, Terrain::Grassland, true);
    crate::progression::grant_technology(
        r,
        &mut w,
        actor,
        r.resource(ids.uranium).reveal_tech.unwrap(),
    );
    assert_eq!(
        w.state().players().get(other).unwrap().remembered[site.index()],
        expected
    );
    expected.resource = ids.uranium;
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.remembered[site.index()], expected);
    assert!(!p.discovered.contains(hidden.index()));
    assert_eq!(p.remembered[hidden.index()], unexplored);
    assert!(!p.visible.contains(site.index()));
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_crabs_lost_under_fog() {
    let d: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    for k in ["start", "end"] {
        let plots = &d[k]["plots"];
        assert_eq!(plots[3196]["t"], "TERRAIN_COAST");
        assert_eq!(plots[3197]["t"], "TERRAIN_COAST");
        assert_eq!(plots[3198]["f"], "FEATURE_VOLCANO");
    }
    assert_eq!(d["start"]["plots"][3197]["r"], "RESOURCE_CRABS");
    assert!(d["end"]["plots"][3197]["r"].is_null());
    // The two saves establish removal. Supply an eruption, a nearby city and
    // prior exploration to exercise the effects on fogged adjacency queries.
    let (r, ids) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(84, 54, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [actor, dead] = [(); 2].map(|_| add_player(&mut w));
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::Gitarja));
    w.player_mut(actor).unwrap().insert_tech(ids.shipbuilding);
    let shore = PlotId::new(3196);
    let site = PlotId::new(3197);
    let vent = PlotId::new(3198);
    for p in [shore, site] {
        w.set_terrain(p, Terrain::Coast, false);
    }
    w.set_terrain(vent, Terrain::Mountain, false);
    w.set_feature(vent, Feature::Volcano);
    let crabs = r.resources.iter().find(|d| d.key == "crabs").unwrap().kind;
    w.set_resource(site, crabs);
    crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(3195),
        String::new(),
    );
    for p in [actor, dead] {
        remember(&mut w, p, site);
    }
    w.mark_defeated(dead);
    let mut expected = w.state().players().get(actor).unwrap().remembered[site.index()];
    assert_eq!(expected.resource, crabs);
    w.set_improvement(site, ids.fishing_boats);
    improvement_site(r, w.state(), actor, shore, ids.kampung).unwrap();
    let gold = district_adjacency_yields(r, w.state(), ids.harbor, shore).gold;
    w.edit_climate(|c| {
        c.disasters.volcanoes.push(c6_state::disasters::Volcano {
            plot: vent,
            named: true,
            active_since: Some(1),
            eruptions: [0; 3],
        })
    });
    let event = EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano && e.severity == Severity::Minor)
        .unwrap();
    apply(
        r,
        &mut w,
        Candidate {
            event,
            site: 0,
            weight: 1,
            warming: 0,
        },
    );
    assert!(w.state().board().resource(site).is_none());
    assert_eq!(
        w.state().players().get(dead).unwrap().remembered[site.index()].resource,
        crabs
    );
    expected.resource = ResourceKind::NONE;
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.remembered[site.index()], expected);
    assert!(!p.visible.contains(site.index()));
    assert!(improvement_site(r, w.state(), actor, shore, ids.kampung).is_err());
    assert_eq!(
        gold - district_adjacency_yields(r, w.state(), ids.harbor, shore).gold,
        100
    );
}
