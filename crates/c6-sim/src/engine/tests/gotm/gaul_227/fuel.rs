use super::*;
use crate::economy::{power, stockpile};
use crate::state::climate::{Consumption, Fuel};
use c6_core::ResourceKind;
use c6_rules::{MilitaryFormation::*, great_people::actions::Legacy};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_final_upkeep_and_climate_accounts() {
    let pair = pair();
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut cities = Vec::new();
    for row in pair["cities"].as_array().unwrap() {
        let id = crate::lifecycle::apply_found_city(
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        );
        cities.push((id, &row["id"]));
    }
    let fuels = [ResourceKind::Coal, ResourceKind::Oil, ResourceKind::Uranium];
    for (index, plot) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if plot["o"] != 0 || plot["im"].is_null() {
            continue;
        }
        let Some(&kind) = fuels
            .iter()
            .find(|&&k| plot["r"] == format!("RESOURCE_{}", r.resource(k).key.to_uppercase()))
        else {
            continue;
        };
        let city = cities.iter().find(|(_, id)| **id == plot["oc"]).unwrap().0;
        let p = PlotId::new(index as u32);
        let improvement = r.resource(kind).improvement;
        assert_eq!(
            plot["im"],
            format!(
                "IMPROVEMENT_{}",
                r.improvement(improvement).key.to_uppercase()
            )
        );
        assert_eq!(plot["p"], false);
        w.transfer_territory(city, p);
        w.set_resource(p, kind);
        w.set_improvement(p, improvement);
    }
    w.set_turn(221);
    let records = &pair["fuel_resources"];
    // Supply the opening inventories implied by the closing stock assuming
    // no other transactions. This does not date the Wells or the purchases.
    for (kind, opening) in fuels.into_iter().zip([50, 41, 50]) {
        let p = w.player_mut(A).unwrap();
        p.techs
            .insert(r.resource(kind).reveal_tech.unwrap().index());
        p.strategic_stock[kind.index()] = opening;
        let row = &records[&r.resource(kind).key];
        // Remove this activation's counters from the imported running totals.
        w.climate_mut().account_mut(A).fuels.push(Fuel {
            resource: kind,
            total: Consumption {
                raw_q8: (num(&row["raw"]) - num(&row["raw_turn"])) as i32,
                weighted_q8: (num(&row["total"]) - num(&row["turn"])) as i32,
            },
            turn: Consumption::default(),
        });
    }
    w.retire_person(A, Legacy::IroncladCoal);
    let tech = r
        .techs
        .iter()
        .find(|t| t.key == "advanced_power_cells")
        .unwrap();
    w.player_mut(A).unwrap().techs.insert(tech.kind.index());
    for row in pair["fuel_units"].as_array().unwrap() {
        let kind = r.units.iter().find(|d| row[0] == d.key).unwrap().kind;
        let id = crate::world::spawn_unit(&mut w, A, kind, PlotId::new(num(&row[1])), None);
        w.edit_unit(id, |u| {
            u.formation = [Single, Corps, Army][num(&row[2]) as usize]
        });
        w.edit_unit_grants(id, |g| {
            g.ignore_resource_maintenance = row[3].as_bool().unwrap()
        });
    }
    let gross = stockpile::accumulation(r, w.state(), w.state().players().get(A).unwrap());
    let extraction = stockpile::collect(&mut w, A);
    power::military_upkeep(&mut w, A);
    // No plant demand is supplied. The independent power counters are zero.
    crate::economy::power::refresh_demand(&mut w, A);
    assert!(power::dispatch(&mut w, A, Some(extraction)).is_empty());
    let s = w.state();
    let p = s.players().get(A).unwrap();
    let account = s.climate().account(A).unwrap();
    for (kind, net) in fuels.into_iter().zip([20, 13, 9]) {
        let row = &records[&r.resource(kind).key];
        let rate = p.resource_rate(kind);
        assert_eq!(rate.net(), net);
        assert_eq!(row["units"], rate.units);
        assert_eq!(row["power_q8"], rate.power * 256);
        assert_eq!(row["extracted_q8"], rate.extracted * 256);
        assert_eq!(row["free"], gross[kind.index()] - rate.extracted);
        assert_eq!(row["stock"], p.strategic_amount(kind));
        let f = account.fuels.iter().find(|f| f.resource == kind).unwrap();
        assert_eq!(row["turn"], f.turn.weighted_q8);
        assert_eq!(row["raw_turn"], f.turn.raw_q8);
        assert_eq!(row["total"], f.total.weighted_q8);
        assert_eq!(row["raw"], f.total.raw_q8);
    }
    assert_eq!(
        pair["turns"][220]["stats"]["CO2"],
        account.co2(r, s.game_speed(), false)
    );
}
