//! The past timeline fixes each offer. The moments independently identify
//! the birthplaces and classify the awards, including one Gold patronage.
use super::*;
use crate::state::great_people::RecruitmentKind;
use c6_rules::{Era::*, GreatPersonClass};

#[test]
#[ignore = "requires GOTM 228 recruitment, moment and city histories"]
fn gotm_228_recruitment_moments() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let rows = d["recruitment"].as_array().unwrap();
    let eras = [Ancient, Classical, Medieval, Renaissance, Industrial];
    let mut hosts = Vec::new();
    let mut points = 0;
    for (index, row) in rows.iter().enumerate() {
        let turn = num(&row["turn"]);
        let event = &row["moment"];
        for (n, name) in [
            (0, "WASHINGTON"),
            (1, "BALTIMORE"),
            (2, "ST_LOUIS"),
            (3, "BOSTON"),
            (10, "CHICAGO"),
        ] {
            let city = &d["cities"][n];
            let founded = num(&city["founded"]);
            if founded > turn || hosts.iter().any(|&(j, _)| j == n) {
                continue;
            }
            w.set_turn(founded);
            let plot = PlotId::new(num(&city["plot"]));
            let id = crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                A,
                UnitId::NONE,
                plot,
                format!("LOC_CITY_NAME_{name}"),
            );
            hosts.push((n, id));
        }
        w.set_turn(turn);
        w.set_world_era(eras[num(&event["era"]) as usize]);
        // Supply only the competing districts for each class. This is a
        // placement control, not an estimate of their completion turns.
        let districts: &[(usize, u32, DistrictRole)] = match turn {
            68 => &[
                (0, 2744, DistrictRole::CommercialHub),
                (1, 2572, DistrictRole::CommercialHub),
                (2, 2906, DistrictRole::CommercialHub),
            ],
            91 => &[(3, 2915, DistrictRole::CommercialHub)],
            115 => &[
                (1, 2655, DistrictRole::IndustrialZone),
                (3, 2830, DistrictRole::IndustrialZone),
            ],
            176 => &[
                (0, 2745, DistrictRole::TheaterSquare),
                (1, 2571, DistrictRole::TheaterSquare),
                (2, 2737, DistrictRole::TheaterSquare),
            ],
            _ => &[],
        };
        for &(n, site, role) in districts {
            let plot = PlotId::new(site);
            let city = hosts[n].1;
            w.transfer_territory(city, plot);
            w.set_feature(plot, Feature::None);
            complete_site(&mut w, city, plot, role);
        }
        // T202 St. Louis overtakes Washington during the activation.
        for &(n, id) in &hosts {
            let city = &d["cities"][n];
            let pop = if turn == 203 {
                &city["pop"]
            } else {
                &city["population"][(turn + 1).to_string()]
            };
            w.edit_city(id, |c| c.population = num(pop) as u16);
        }
        let gold = event["kind"] == "PATRONAGE_GOLD_OVER_HALF";
        if gold {
            w.change_person_points(A, GreatPersonClass::Admiral, 6000);
            w.player_mut(A).unwrap().set_gold(110000);
        }
        let id = recruit(
            &mut w,
            row["person"].as_str().unwrap(),
            num(&row["cost"]) as i32,
            gold,
        );
        let item = w
            .state()
            .great_people()
            .recruitment_moments(A)
            .nth(index)
            .unwrap();
        assert_eq!(item.turn, turn);
        assert_eq!(item.person.definition().unwrap().key, row["person"]);
        // Ten Comandante Generals precede the Babylon pack in the save.
        // The engine's timeline excludes these non-recruitable individuals.
        let raw = num(&event["person"]);
        let offset = if raw >= 188 { 10 } else { 0 };
        assert_eq!(u32::from(item.person.0), raw - offset);
        assert_eq!(item.plot.index(), event["plot"], "turn {turn}");
        assert_eq!(item.city_name.as_deref(), event["city"].as_str());
        assert_eq!(item.world_era as u8, event["era"]);
        assert_eq!(
            item.kind,
            match event["kind"].as_str().unwrap() {
                "GAME_ERA" => RecruitmentKind::GameEra,
                "PAST_ERA" => RecruitmentKind::PastEra,
                "PATRONAGE_GOLD_OVER_HALF" => RecruitmentKind::Gold,
                _ => unreachable!(),
            }
        );
        assert_eq!(item.era_score, event["score"]);
        points += item.era_score;
        if gold {
            assert_eq!(w.state().players().get(A).unwrap().gold, 0);
            assert!(w.state().units().get(id).unwrap().movement.is_zero());
        }
    }
    assert_eq!(points, 19);
    for (_, city) in hosts {
        w.edit_city(city, |c| c.name.clear());
    }
    let loaded: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let history = loaded.great_people().recruitment_moments(A);
    assert!(
        history
            .map(|m| m.city_name.as_deref())
            .eq(rows.iter().map(|v| v["moment"]["city"].as_str()))
    );
}
