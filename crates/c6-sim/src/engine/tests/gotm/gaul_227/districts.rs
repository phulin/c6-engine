//! Independent district output controls. Completion dates and policy choices
//! are not recoverable from the district inventory.
use super::*;
use c6_core::CityId;
use c6_rules::Alliance;
use c6_state::diplomacy::{Deal, Terms};

pub(super) fn complete(
    w: &mut WorldMut<'_>,
    city: CityId,
    record: &Value,
    kind: c6_core::DistrictKind,
    site: u32,
) {
    let (r, _) = stock_rules();
    let name = format!(
        "DISTRICT_{}",
        r.district(kind)
            .key
            .trim_end_matches("_square")
            .to_ascii_uppercase()
    );
    assert!(
        record["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["plot"] == site && d["type"] == name && d["complete"] == true)
    );
    let plot = PlotId::new(site);
    w.transfer_territory(city, plot);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
}

pub(super) fn campuses(pair: &Value, s: &GameState, cities: [CityId; 3]) {
    let (r, i) = stock_rules();
    let mut trial = s.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
    let graph = |key: &str, t: usize| {
        let entry = &pair["graphs"][key][t - 1];
        assert_eq!(entry[0], t);
        (entry[1].as_f64().unwrap() * 256.) as i64
    };
    let income = |s: &GameState, id| {
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), id).income
    };
    let fourth = &pair["cities"][3];
    assert_eq!(fourth["founded"], 54);
    let mut new_city = None;
    for (n, (site, t, base)) in [(3344, 54, 3), (3590, 59, 2), (2670, 66, 4)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            pair["graphs"]["TOTALDISTRICTSBUILT"][n],
            serde_json::json!([t, 1.0])
        );
        let id = cities[n];
        let record = &pair["cities"][n];
        let sample = report(pair, record);
        let pop = num(&sample["Population"][t.to_string()]) as u16;
        assert_eq!(sample["Population"][(t + 1).to_string()], pop);
        w.edit_city(id, |c| c.population = pop);
        if n == 2 {
            let policy = r
                .policies
                .iter()
                .find(|p| p.key == "natural_philosophy")
                .unwrap()
                .kind;
            w.player_mut(A).unwrap().active_policies_mut().push(policy);
        }
        let before = income(w.state(), id).science;
        assert_eq!(sample["Science"][t.to_string()], before / 256);
        complete(&mut w, id, record, i.campus, site);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), i.campus, PlotId::new(site)).science,
            base * 100
        );
        let after = income(w.state(), id).science;
        assert_eq!(sample["Science"][(t + 1).to_string()], after / 256);
        assert_eq!(
            economy::treasury::gold_budget(r, i, w.state(), A).districts,
            100 * (n as i64 + 1)
        );
        if n == 0 {
            // Founding precedes the next luxury allocation.
            w.set_turn(num(&fourth["founded"]));
            let city = crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                A,
                UnitId::NONE,
                PlotId::new(num(&fourth["plot"])),
                String::new(),
            );
            new_city = Some(city);
            let first = income(w.state(), city);
            assert_eq!(
                graph("SCIENCEPERTURN", 55) - graph("SCIENCEPERTURN", 54),
                after - before + first.science
            );
            assert_eq!(graph("CULTURE", 55) - graph("CULTURE", 54), first.culture);
            economy::allocate_luxuries(r, &mut w, A);
        } else if n == 1 {
            let city = new_city.unwrap();
            let sample = report(pair, fourth);
            assert_eq!(sample["Population"]["59"], 1);
            let first = income(w.state(), city);
            w.edit_city(city, |c| {
                c.population = num(&sample["Population"]["60"]) as u16
            });
            let next = income(w.state(), city);
            assert_eq!(
                graph("SCIENCEPERTURN", 60) - graph("SCIENCEPERTURN", 59),
                after - before + next.science - first.science
            );
        }
    }
}

fn alliance(w: &mut WorldMut<'_>) {
    let vilnius = minor(w, CityState::Vilnius);
    w.add_envoys(A, vilnius, 3);
    let b = PlayerId::new(1);
    w.set_met(A, b);
    w.add_deal(Deal {
        from: A,
        to: b,
        active: true,
        expires: w.state().turn() + 30,
        terms: Terms {
            alliance: Some(Alliance::Research),
            ..Default::default()
        },
    });
}

pub(super) fn theaters(pair: &Value, s: &GameState, cities: &[(CityId, &Value)]) {
    let (r, i) = stock_rules();
    let mut trial = s.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
    let (third, record) = cities[2];
    complete(&mut w, third, record, i.entertainment_complex, 3090);
    assert_eq!(
        pair["end"]["plots"][3174]["wonder_type"],
        "BUILDING_ESTADIO_DO_MARACANA"
    );
    for (n, site) in [(0, 3173), (2, 3006)] {
        let (id, record) = cities[n];
        complete(&mut w, id, record, i.theater_square, site);
    }
    let theater = |s: &GameState, site| {
        let id = s.board().district(PlotId::new(site)).unwrap();
        economy::district_output(r, s, id).unwrap().culture
    };
    // A single pair of Mines, Estadio and the Entertainment Complex
    // at the first site. Two pairs and the same complex at the second.
    assert_eq!(theater(w.state(), 3173), 500);
    assert_eq!(theater(w.state(), 3006), 400);
    // Counterfactual, independent of the archived diplomacy.
    alliance(&mut w);
    for (points, odd, even) in [(0, 7, 6), (320, 10, 8), (960, 12, 10)] {
        w.set_alliance_points(A, PlayerId::new(1), points);
        assert_eq!(theater(w.state(), 3173), odd * 100);
        assert_eq!(theater(w.state(), 3006), even * 100);
    }
}

#[test]
fn theater_truncates_alliance_adjacency_before_city_income() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    w.player_mut(A).unwrap().set_leader(Some(Leader::Ambiorix));
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(44),
        String::new(),
    );
    let plot = PlotId::new(46);
    w.claim_plot_for_city(city, plot);
    for p in [45, 47] {
        w.set_terrain(PlotId::new(p), Terrain::Grassland, true);
        w.set_improvement(PlotId::new(p), i.mine);
    }
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.theater_square,
            plot,
        },
    );
    let did = w.state().board().district(plot).unwrap();
    alliance(&mut w);
    let culture = |s: &GameState| {
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city)
            .income
            .culture
    };
    let start = culture(w.state());
    for (points, whole) in [(0, 1), (320, 2), (960, 2)] {
        w.set_alliance_points(A, PlayerId::new(1), points);
        assert_eq!(
            economy::district_output(r, w.state(), did).unwrap().culture,
            whole * 100
        );
        assert_eq!(culture(w.state()) - start, i64::from(whole - 1) * 256);
    }
}

// A separate transfer control. The acquired city in 227 had only a Campus
// beyond its center when its owner changed.
#[test]
fn industrial_replacement_rebuilds_the_garrison_in_both_directions() {
    use crate::combat::strikes::{self, Site};
    use crate::lifecycle::{apply_found_city, ownership};
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(12, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [gaul, other] = [13, 21].map(|center| {
        let owner = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            120,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        owner
    });
    let leader = r.leader(Some(Leader::Ambiorix)).unwrap();
    crate::traits::initialize(r, &mut w, gaul, leader);
    let city = apply_found_city(
        r,
        i,
        &mut w,
        other,
        UnitId::NONE,
        PlotId::new(78),
        String::new(),
    );
    let [zone, fort] = [(i.industrial_zone, 76), (i.encampment, 80)].map(|(kind, n)| {
        let plot = PlotId::new(n);
        w.claim_plot_for_city(city, plot);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District { kind, plot },
        );
        w.state().board().district(plot).unwrap()
    });
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::Building(i.ancient_walls),
    );
    w.edit_district(fort, |d| d.hp = 63);
    let initial = *w.state().districts().get(zone).unwrap();
    assert_eq!(initial.max_hp, 0);
    ownership::transfer(r, &mut w, city, gaul, 100);
    strikes::restore(&mut w, city);
    let d = w.state().districts().get(zone).unwrap();
    assert_eq!(d.kind, leader.district(i.industrial_zone));
    assert_eq!(d.construction_cost, initial.construction_cost);
    assert_eq!(
        (d.hp, d.max_hp, d.outer_hp, d.outer_max_hp),
        (100, 100, 100, 100)
    );
    assert_eq!(
        strikes::origin(r, w.state(), gaul, Site::District(zone)),
        Some((city, initial.plot))
    );
    assert_eq!(w.state().districts().get(fort).unwrap().hp, 63);
    w.edit_district(zone, |d| {
        d.hp = 42;
        d.outer_hp = 11;
    });
    ownership::transfer(r, &mut w, city, other, 100);
    strikes::restore(&mut w, city);
    let d = w.state().districts().get(zone).unwrap();
    assert_eq!(d.kind, i.industrial_zone);
    assert_eq!((d.hp, d.max_hp, d.outer_hp, d.outer_max_hp), (0, 0, 0, 0));
    assert_eq!(
        strikes::origin(r, w.state(), other, Site::District(zone)),
        None
    );
    assert_eq!(w.state().districts().get(fort).unwrap().hp, 63);
    ownership::transfer(r, &mut w, city, gaul, 100);
    let d = w.state().districts().get(zone).unwrap();
    assert_eq!((d.hp, d.outer_hp), (100, 100));
}
