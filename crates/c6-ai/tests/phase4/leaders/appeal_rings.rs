//! Optional stock district check. Set C6_GOTM_JSON to the output of
//! scripts/gotm/extract.py and C6_DISTRICT to a stock key, e.g. oppidum.
//! cargo test -p c6-ai --test phase4 saved_district_appeal -- --ignored --nocapture
//!
//! Each case is an independent seven-plot test on the phase4 fixture.
//! There is no save loading or turn replay. Restrict to owned land away
//! from foreign districts. Test Conservation separately because civic
//! history and clearing followed by replanting aren't known.
use super::super::*;
use c6_core::{Direction, EntityId, HexGeometry};
use c6_rules::Feature;
use c6_sim::{economy::construction::complete_item, progression::parks::appeal};
use c6_state::ProductionItem;
use serde::Deserialize;

#[derive(Deserialize)]
struct Pair {
    start: Map,
    end: Map,
    cities: Vec<LocalCity>,
}
#[derive(Deserialize)]
struct Map {
    width: u16,
    height: u16,
    wrap: bool,
    plots: Vec<Tile>,
}
#[derive(Deserialize)]
struct Tile {
    t: String,
    f: Option<String>,
    im: Option<String>,
    o: Option<u8>,
    ri: bool,
    p: bool,
    #[serde(default)]
    placed: bool,
    saved_appeal: i32,
}
#[derive(Deserialize)]
struct LocalCity {
    districts: Vec<Site>,
    wonders: Vec<Site>,
}
#[derive(Deserialize)]
struct Site {
    plot: usize,
    r#type: String,
    complete: Option<bool>,
}

fn key(site: &Site) -> String {
    let name = site.r#type.split_once('_').unwrap().1.to_ascii_lowercase();
    if name == "theater" {
        "theater_square".into()
    } else {
        name
    }
}

#[test]
#[ignore = "requires shared extract.py JSON"]
fn saved_district_appeal() {
    let pair: Pair = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let focus = std::env::var("C6_DISTRICT").unwrap();
    let (r, _) = stock_rules();
    let map = &pair.end;
    let g = HexGeometry::new(map.width, map.height, map.wrap);
    let mut districts = vec![None; g.plot_count()];
    let mut wonders = Vec::new();
    for city in &pair.cities {
        for site in &city.districts {
            if site.complete == Some(true) {
                districts[site.plot] = Some(key(site));
            }
        }
        for site in &city.wonders {
            let name = key(site);
            wonders.push((
                site.plot,
                r.wonders.iter().find(|d| d.key == name).expect(&name).kind,
            ));
        }
    }
    let mut checked = 0;
    let mut corrected = 0;
    let mut raw = 0;
    let mut misses = Vec::new();
    for (index, tile) in map.plots.iter().enumerate() {
        if tile.o != Some(0) || matches!(tile.t.as_str(), "TERRAIN_COAST" | "TERRAIN_OCEAN") {
            continue;
        }
        let neighbors = g.neighbors_raw(PlotId::new(index as u32));
        let ring = || {
            neighbors
                .into_iter()
                .filter_map(PlotId::into_option)
                .map(|n| n.index())
        };
        if !ring().any(|j| districts[j].as_ref() == Some(&focus))
            || ring().any(|j| map.plots[j].placed && map.plots[j].o != Some(0))
        {
            continue;
        }
        let target = plot(8);
        let (_, (control, model, conservation)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 17);
            let local = w.state().board().geometry().neighbors_raw(target);
            let mut deferred = Vec::new();
            let mut sites = Vec::new();
            for (source, a) in neighbors
                .into_iter()
                .zip(local)
                .chain([(PlotId::new(index as u32), target)])
            {
                let Some(source) = source.into_option() else {
                    continue;
                };
                let j = source.index();
                sites.push((j, a));
                let q = &map.plots[j];
                if q.o == Some(0) {
                    w.claim_plot_for_city(city, a);
                }
                // Only coastal and mountain terrain contribute to the adjacent score.
                let terrain = match q.t.as_str() {
                    "TERRAIN_COAST" => Terrain::Coast,
                    "TERRAIN_OCEAN" => Terrain::Ocean,
                    t if t.ends_with("_MOUNTAIN") => Terrain::Mountain,
                    _ => Terrain::Grassland,
                };
                w.set_terrain(a, terrain, false);
                let f = match q.f.as_deref() {
                    None => Feature::None,
                    Some("FEATURE_JUNGLE") => Feature::Rainforest,
                    Some("FEATURE_MARSH") => Feature::Marsh,
                    Some("FEATURE_FOREST") => Feature::Woods,
                    Some("FEATURE_OASIS") => Feature::Oasis,
                    Some("FEATURE_REEF") => Feature::Reef,
                    Some("FEATURE_VOLCANO") => Feature::Volcano,
                    Some("FEATURE_VOLCANIC_SOIL") => Feature::VolcanicSoil,
                    Some("FEATURE_GEOTHERMAL_FISSURE") => Feature::GeothermalFissure,
                    Some(x) if x.starts_with("FEATURE_FLOODPLAINS") => Feature::Floodplains,
                    other => panic!("unmapped feature {other:?} at {j}"),
                };
                if f == Feature::Woods && pair.start.plots[j].f != q.f {
                    w.plant_forest(a);
                } else {
                    w.set_feature(a, f);
                }
                if let Some(name) = &q.im {
                    let k = name.trim_start_matches("IMPROVEMENT_").to_ascii_lowercase();
                    let def = r.improvements.iter().find(|d| d.key == k).expect(name);
                    w.set_improvement(a, def.kind);
                    if q.p {
                        w.set_improvement_pillaged(a, true);
                    }
                }
                if let Some(name) = &districts[j] {
                    let kind = r
                        .districts
                        .iter()
                        .find(|d| d.key == *name)
                        .expect(name)
                        .kind;
                    let item = ProductionItem::District { kind, plot: a };
                    if name == &focus {
                        deferred.push(item);
                    } else {
                        complete_item(r, w, &SimRuntime::rebuild(w.state()), city, item);
                    }
                }
            }
            if tile.ri {
                w.set_river(target, Direction::East);
            }
            // A global Appeal modifier can apply even when its wonder is outside the ring.
            for &(j, k) in &wonders {
                if let Some(&(_, a)) = sites.iter().find(|(n, _)| *n == j) {
                    w.complete_wonder(k, city, a);
                } else if r.wonder(k).modifiers.iter().any(|m| {
                    matches!(
                        m.channel,
                        c6_rules::Channel::FeatureAppeal | c6_rules::Channel::Appeal
                    )
                }) {
                    w.complete_wonder(k, city, plot(2));
                }
            }
            let control = appeal(r, w.state(), target);
            for item in deferred {
                complete_item(r, w, &SimRuntime::rebuild(w.state()), city, item);
            }
            let model = appeal(r, w.state(), target);
            w.player_mut(A)
                .unwrap()
                .insert_civic(r.forest_planting.unwrap());
            (control, model, appeal(r, w.state(), target))
        });
        checked += 1;
        raw += usize::from(model == tile.saved_appeal);
        corrected += usize::from(control != tile.saved_appeal && model == tile.saved_appeal);
        if conservation != tile.saved_appeal {
            misses.push((index, tile.saved_appeal, model, conservation));
        }
    }
    println!(
        "{focus}: {checked} checked, {raw} matched before Conservation, {corrected} corrected by the district, {} matched with Conservation",
        checked - misses.len()
    );
    assert!(checked > 0);
    assert!(
        misses.is_empty(),
        "plot, saved, model, Conservation: {misses:?}"
    );
}
