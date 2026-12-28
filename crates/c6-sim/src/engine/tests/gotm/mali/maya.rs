//! GOTM 226, Maya seat 6. Reconstruct the district sites separately
//! from the T77 first-unique event. No band played here in the ledger.
use super::shows::{band, found};
use super::*;
use crate::{
    modifiers::{self, EvalContext},
    progression::concerts,
};
use c6_core::{CityId, DistrictKind, EntityId};
use c6_rules::{Channel, TargetKind};
use c6_state::{MomentKey, WorldMut};

fn maya(w: &mut WorldMut<'_>, owner: PlayerId) -> DistrictKind {
    let (r, i) = stock_rules();
    let kind = r
        .leader(Some(Leader::LadySixSky))
        .unwrap()
        .district(i.campus);
    let mut player = w.player_mut(owner).unwrap();
    player.set_leader(Some(Leader::LadySixSky));
    player.unique_districts_mut().insert(kind.index());
    kind
}

#[test]
fn gotm_226_maya_capital_radius_and_local_growth() {
    let (r, i) = stock_rules();
    let owner = PlayerId::new(0);
    for (site, percent) in [(2, 10), (1, -15)] {
        let (mut s, capital) = synthetic_capital();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        maya(&mut w, owner);
        let new = found(&mut w, owner, site);
        let builders = w
            .state()
            .units()
            .iter()
            .filter(|(_, u)| u.kind == i.builder)
            .count();
        assert_eq!(builders, usize::from(site == 2));
        for (city, pct) in [(capital, 0), (new, percent)] {
            let y = modifiers::sum_yields(
                r,
                w.state(),
                TargetKind::City,
                Channel::LocalYieldPercent,
                &EvalContext::for_city(owner, city),
            );
            assert_eq!(
                [y.food, y.production, y.gold, y.science, y.culture, y.faith],
                [pct; 6]
            );
        }
        w.set_river(PlotId::new(site), Direction::East);
        assert_eq!(economy::city_housing(r, w.state(), new), 2);
        let luxury = r.resources.iter().find(|d| d.key == "coffee").unwrap().kind;
        let farm = PlotId::new(site + 1);
        w.set_resource(farm, luxury);
        w.set_resource(PlotId::new(site - 1), luxury);
        assert_eq!(economy::city_amenities(r, w.state(), new).luxuries, 2);
        let gold = |s: &GameState| economy::plot_yields(r, s, farm, Some(owner)).gold;
        let base = gold(w.state());
        w.set_improvement(farm, i.farm);
        assert_eq!(gold(w.state()), base + 100);
        assert_eq!(economy::city_housing(r, w.state(), new), 3);
        w.set_improvement(PlotId::new(site - 1), i.farm);
        assert_eq!(economy::city_housing(r, w.state(), new), 5);
        w.set_improvement_pillaged(farm, true);
        assert_eq!(economy::city_housing(r, w.state(), new), 3);
        assert_eq!(gold(w.state()), base);
    }
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    let r = stock_rules().0;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, city, item);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maya_observatories() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [mali, owner] = [0, 6].map(PlayerId::new);
    let kind = maya(&mut w, owner);
    let def = r.district(kind);
    assert_eq!(
        (
            def.collection_index,
            def.replaces,
            def.cost,
            def.maintenance
        ),
        (30, Some(i.campus), 27, 1)
    );
    let grants = ProductionItem::Project(
        r.projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    let space = r
        .promotions
        .iter()
        .find(|p| p.key == "space_rock")
        .unwrap()
        .kind;
    let capital = found(&mut w, owner, 3115);
    let second = found(&mut w, owner, 3450);
    let plot = PlotId::new(3365);
    w.transfer_territory(second, plot);
    let district = ProductionItem::District { kind, plot };
    assert!(economy::can_produce(r, w.state(), second, district).is_err());
    {
        let mut p = w.player_mut(owner).unwrap();
        p.set_computer_difficulty(Some(Difficulty::Deity));
        for tech in [
            i.writing,
            i.mining,
            r.building(i.university).prereq_tech.unwrap(),
            i.chemistry,
        ] {
            p.insert_tech(tech);
        }
    }
    assert!(
        economy::can_produce(
            r,
            w.state(),
            second,
            ProductionItem::District {
                kind: i.campus,
                plot
            }
        )
        .is_err()
    );
    // Stage two farms and hold net amenities at -1. The completion
    // and population are dated, the source of the Science jump is not.
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 3450)
        .unwrap();
    w.set_turn(77);
    w.edit_city(second, |c| {
        c.population = num(&row["Population"]["77"]) as u16;
        c.luxury_amenities = 5;
    });
    for n in [3366, 3449] {
        let q = PlotId::new(n);
        w.transfer_territory(second, q);
        w.set_improvement(q, i.farm);
    }
    economy::can_produce(r, w.state(), second, district).unwrap();
    assert_eq!(
        economy::city_output_whole(r, w.state(), second)[3],
        num(&row["Science"]["77"]) as i32
    );
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    complete(&mut w, second, district);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueDistrict(kind)))
    );
    assert_eq!(
        economy::city_output_whole(r, w.state(), second)[3],
        num(&row["Science"]["78"]) as i32
    );
    w.set_turn(243);
    w.set_met(mali, owner);
    w.set_open_borders(owner, mali, true);
    let third = found(&mut w, owner, 2780);
    let fifth = found(&mut w, owner, 2615);
    let sixth = found(&mut w, owner, 2361);
    let eighth = found(&mut w, owner, 2521);
    let tenth = found(&mut w, owner, 2450);
    // Only districts that affect the pair counts. 2528 is an internal
    // Wonder district and Spaceport 2698 is unfinished.
    for (city, n, k) in [
        (sixth, 2444, i.theater_square),
        (third, 2612, i.entertainment_complex),
        (third, 2863, i.encampment),
        (third, 2864, i.industrial_zone),
    ] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(&mut w, city, ProductionItem::District { kind: k, plot });
    }
    for (city, n, science) in [
        (second, 3365, 1),
        (sixth, 2529, 4),
        (fifth, 2614, 1),
        (third, 2867, 4),
        (capital, 2947, 5),
        (eighth, 2353, 7),
        (tenth, 2536, 0),
    ] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        for q in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let entry = &pair["end"]["plots"][q.index()];
            let imp = match entry["im"].as_str() {
                Some("IMPROVEMENT_FARM") => i.farm,
                Some("IMPROVEMENT_PLANTATION") => i.plantation,
                _ => continue,
            };
            assert_eq!(entry["p"], false);
            if w.state().board().owner(q).is_none() {
                w.transfer_territory(city, q);
            }
            w.set_improvement(q, imp);
        }
        let item = ProductionItem::District { kind, plot };
        if n == 2536 {
            order(&mut w, city, item);
        } else if n != 3365 {
            complete(&mut w, city, item);
        }
        let id = w.state().board().district(plot).unwrap();
        assert_eq!(
            economy::district_output(r, w.state(), id).unwrap().science,
            100 * science,
            "plot {n}"
        );
        let unit = band(&mut w, plot, "Political Hippos", 4, 750);
        assert!(concerts::prepare(r, w.state(), mali, unit).is_none());
        if n != 2536 {
            economy::can_produce(r, w.state(), city, grants).unwrap();
            for k in [i.library, i.university, i.research_lab] {
                let item = ProductionItem::Building(k);
                economy::can_produce(r, w.state(), city, item).unwrap();
                complete(&mut w, city, item);
                assert!(
                    w.state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .building_plots
                        .contains(&(k, plot))
                );
            }
            let q = concerts::prepare(r, w.state(), mali, unit).unwrap();
            assert_eq!((q.base_tourism, q.effective_level), (500, 4));
        } else {
            assert!(economy::can_produce(r, w.state(), city, grants).is_err());
            assert!(
                economy::can_produce(r, w.state(), city, ProductionItem::Building(i.library))
                    .is_err()
            );
        }
        w.edit_unit(unit, |u| {
            u.promotions.insert(space.index());
        });
        let q = concerts::prepare(r, w.state(), mali, unit);
        if n == 2536 {
            assert!(q.is_none());
            continue;
        }
        let q = q.unwrap();
        assert_eq!((q.base_tourism, q.effective_level), (1000, 5));
        if n == 2353 {
            let plantation = PlotId::new(2354);
            w.set_improvement_pillaged(plantation, true);
            assert_eq!(
                economy::district_output(r, w.state(), id).unwrap().science,
                500
            );
        }
    }
    let farm = PlotId::new(2613);
    assert_eq!(
        economy::improvement_adjacency(r, w.state(), farm, r.improvement(i.farm)).production,
        200
    );
}
