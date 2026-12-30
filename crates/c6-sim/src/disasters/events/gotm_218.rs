use super::*;
use crate::economy::{construction::improvement_site, district_adjacency_yields};
use crate::state::{Board, Player, PlayerKind};
use c6_core::{DistrictKind, ImprovementKind};
use c6_core::{PlayerId, ResourceKind, UnitId};
use c6_rules::{Leader, disasters::Severity, stock_rules};

fn add_player(w: &mut WorldMut<'_>) -> PlayerId {
    let r = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        84 * 54,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ))
}
fn remember(w: &mut WorldMut<'_>, actor: PlayerId, site: PlotId) {
    let m = crate::visibility::snapshot_plot_for_player(stock_rules(), w.state(), actor, site);
    w.update_player_sight(actor, |p, _, _| {
        p.discovered.insert(site.index());
        p.remembered[site.index()] = m;
    });
}
#[test]
fn research_changes_only_the_researchers_explored_resource_layer() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(84, 54, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [actor, other] = [(); 2].map(|_| add_player(&mut w));
    let site = PlotId::new(1106);
    let hidden = PlotId::new(1804);
    for p in [site, hidden] {
        w.set_resource(p, ResourceKind::Uranium);
    }
    for p in [actor, other] {
        remember(&mut w, p, site);
    }
    let mut expected = w.state().players().get(actor).unwrap().remembered[site.index()];
    assert_eq!(expected.resource, ResourceKind::NONE);
    let unexplored = w.state().players().get(actor).unwrap().remembered[hidden.index()];
    w.set_terrain(site, Terrain::Grassland, true);
    crate::progression::grant_technology(
        &mut w,
        actor,
        r.resource(ResourceKind::Uranium).reveal_tech.unwrap(),
    );
    assert_eq!(
        w.state().players().get(other).unwrap().remembered[site.index()],
        expected
    );
    expected.resource = ResourceKind::Uranium;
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
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(84, 54, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [actor, dead] = [(); 2].map(|_| add_player(&mut w));
    w.player_mut(actor).unwrap().leader = Some(Leader::Gitarja);
    w.player_mut(actor)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Shipbuilding.index());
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
    w.set_improvement(site, ImprovementKind::FishingBoats);
    improvement_site(r, w.state(), actor, shore, ImprovementKind::Kampung).unwrap();
    let gold = district_adjacency_yields(r, w.state(), DistrictKind::Harbor, shore).gold;
    {
        let c = w.climate_mut();
        c.disasters
            .volcanoes
            .push(crate::state::disasters::Volcano {
                plot: vent,
                named: true,
                active_since: Some(1),
                eruptions: [0; 3],
            })
    };
    let event = EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano && e.severity == Severity::Minor)
        .unwrap();
    apply(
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
    assert!(improvement_site(r, w.state(), actor, shore, ImprovementKind::Kampung).is_err());
    assert_eq!(
        gold - district_adjacency_yields(r, w.state(), DistrictKind::Harbor, shore).gold,
        100
    );
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 opening and disaster records"]
fn gotm_218_opening_hurricane_exploration() {
    use crate::state::disasters::Storm;
    let d: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(84, 54, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = add_player(&mut w);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    for (index, tile) in d["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let terrain = match tile["t"].as_str().unwrap() {
            "TERRAIN_COAST" => Terrain::Coast,
            "TERRAIN_OCEAN" => Terrain::Ocean,
            _ => continue,
        };
        w.set_terrain(PlotId::from_index(index), terrain, false);
    }
    w.set_turn(147);
    let plots = |data: &serde_json::Value| {
        data.as_array()
            .unwrap()
            .iter()
            .map(|x| PlotId::new(x.as_u64().unwrap() as u32))
            .collect::<Vec<_>>()
    };
    for row in d["hurricanes"].as_array().unwrap() {
        let path = plots(&row["path"]);
        let turn = row["turn"].as_u64().unwrap() as u32;
        let severity = if turn == 101 {
            Severity::Extreme
        } else {
            Severity::Major
        };
        let mut event = Occurrence::new(turn, Source::Hurricane, severity, path[0]);
        event.end_turn += 3;
        event.current = *path.last().unwrap();
        event.direction =
            Some(c6_core::Direction::ALL[row["direction"].as_u64().unwrap() as usize]);
        {
            let c = w.climate_mut();
            let ds = &mut c.disasters;
            ds.storms.push(Storm {
                active: path.len() < 3,
                history: ds.history.len(),
                turn_end_plots: path,
                affected: plots(&row["hits"]),
                name: None,
            });
            ds.history.push(event);
        };
    }
    let live = &w.state().climate().disasters.storms[1];
    let covered = (0..4536)
        .map(PlotId::new)
        .filter(|&p| w.state().active_storms_at(p).next().is_some())
        .collect::<Vec<_>>();
    assert_eq!(
        covered,
        [2588, 2589, 2671, 2672, 2673, 2756, 2757].map(PlotId::new)
    );
    assert!(covered.iter().all(|p| live.affected.contains(p)));
    assert!(live.affected.contains(&PlotId::new(2508)));
    // Controlled Caravel and exploration frontier. The save gives the
    // storm track, not an exploration order or prior sight for this ship.
    let start = PlotId::new(2670);
    let edge = PlotId::new(2671);
    assert_eq!(w.state().board().terrain(start), Terrain::Ocean);
    assert_eq!(w.state().board().terrain(edge), Terrain::Coast);
    let ship = crate::world::spawn_unit(&mut w, actor, c6_core::UnitKind::Caravel, start, None);
    for p in [start, edge] {
        remember(&mut w, actor, p);
    }
    let next = |s: &GameState| {
        let rt = crate::SimRuntime::rebuild(s);
        crate::movement::exploration::destination(
            crate::World::from_parts(r, s, &rt),
            s.units().get(ship).unwrap(),
            &[start],
        )
    };
    assert_eq!(next(w.state()), None);
    w.climate_mut().disasters.storms[1].active = false;
    assert_eq!(next(w.state()), Some(edge));
}

#[test]
fn active_storm_membership_agrees_with_damage_footprints() {
    use crate::state::disasters::Storm;
    for wrap in [true, false] {
        let mut s = GameState::new(
            1,
            1,
            500,
            Board::new(8, 6, wrap, Terrain::Ocean),
            stock_rules().wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for row in c6_rules::weather::STORMS {
            for center in [0, 15, 26, 47].map(PlotId::new) {
                let event = Occurrence::new(1, row.source, row.severity, center);
                {
                    let c = w.climate_mut();
                    c.disasters.history = vec![event];
                    c.disasters.storms = vec![Storm {
                        active: true,
                        history: 0,
                        name: None,
                        turn_end_plots: vec![center],
                        affected: vec![],
                    }];
                };
                let footprint = crate::disasters::footprint(w.state().board(), center, row.hexes);
                for p in (0..48).map(PlotId::new) {
                    assert_eq!(
                        w.state().active_storms_at(p).count(),
                        usize::from(footprint.contains(&p))
                    );
                }
            }
        }
    }
}
