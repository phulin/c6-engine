//! Joint final income control including the damaged Diplomatic Quarter.
use super::*;
use c6_core::BuildingKind;

pub(super) fn check(d: &Value, w: &mut crate::WorldMut<'_>) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    for key in d["techs"].as_array().unwrap() {
        w.player_mut(actor)
            .unwrap()
            .techs
            .insert(r.techs.iter().find(|v| key == &v.key).unwrap().kind.index());
    }
    for key in d["civics"].as_array().unwrap() {
        w.player_mut(actor).unwrap().civics.insert(
            r.civics
                .iter()
                .find(|v| key == &v.key)
                .unwrap()
                .kind
                .index(),
        );
    }
    for (index, row) in d["envoys"].as_array().unwrap().iter().enumerate() {
        let minor = PlayerId::new(8 + index as u32);
        for (major, n) in row.as_array().unwrap().iter().enumerate() {
            if num(n) > 0 {
                let sender = PlayerId::new(major as _);
                w.set_met(sender, minor);
                w.add_envoys(sender, minor, num(n) as u16);
            }
        }
        assert_eq!(
            w.state()
                .suzerain(minor)
                .map(|p| p.index() as i64)
                .unwrap_or(-1),
            d["suzerains"][index]
        );
    }
    w.player_mut(actor).unwrap().pantheon = Some(
        r.beliefs
            .iter()
            .find(|b| b.key == "earth_goddess")
            .unwrap()
            .id,
    );
    // Nine edges carry the Religious Alliance's +2/+1 Faith vectors.
    assert_eq!(
        d["routes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|route| route["bonuses"][0][5] == 512 && route["bonuses"][1][5] == 256)
            .count(),
        9
    );
    for row in d["alliances"].as_array().unwrap() {
        let partner = PlayerId::new(num(&row["seat"]));
        let kind = match row["kind"].as_str().unwrap() {
            "RELIGIOUS" => c6_rules::Alliance::Religious,
            "RESEARCH" => c6_rules::Alliance::Research,
            _ => unreachable!(),
        };
        w.add_deal(crate::state::diplomacy::Deal {
            from: actor,
            to: partner,
            active: true,
            expires: num(&row["turn"]) + 30,
            terms: crate::state::diplomacy::Terms {
                alliance: Some(kind),
                ..Default::default()
            },
        });
        w.set_alliance_points(actor, partner, num(&row["points"]) as i32);
        assert_eq!(w.state().ally_at_level(actor, kind, 2), Some(partner));
        assert_eq!(w.state().ally_at_level(actor, kind, 3), None);
    }
    for (q, row) in d["fertility"].as_object().unwrap() {
        let v = |i: usize| row[i].as_i64().unwrap() as i32;
        w.add_fertility(
            PlotId::new(q.parse().unwrap()),
            c6_core::Yields::whole(v(0), v(1), v(2), v(3), v(4), v(5)),
        );
    }
    for (i, plot) in d["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if plot["o"] != 0 {
            continue;
        }
        if let Some(key) = plot["r"].as_str() {
            let key = key[9..].to_ascii_lowercase();
            if let Some(res) = r.resources.iter().find(|v| v.key == key) {
                w.set_resource(PlotId::new(i as _), res.kind);
                if let Some(t) = res.reveal_tech {
                    assert!(w.state().players().get(actor).unwrap().has_tech(t));
                }
            }
        }
    }
    for c in d["cities"].as_array().unwrap() {
        let id = w
            .state()
            .city_at_plot(PlotId::new(num(&c["plot"])))
            .unwrap()
            .0;
        for b in c["buildings"].as_array().unwrap() {
            let key = b.as_str().unwrap()[9..].to_ascii_lowercase();
            if let Some(b) = r.buildings.iter().find(|v| v.key == key) {
                if !w.state().cities().get(id).unwrap().has_building(b.kind) {
                    economy::create_building(w, id, b.kind);
                }
            }
        }
    }
    let city = w.state().city_at_plot(PlotId::new(3329)).unwrap().0;
    let chancery = r.buildings.iter().find(|b| b.key == "chancery").unwrap();
    let consulate = r.buildings.iter().find(|b| b.key == "consulate").unwrap();
    let next = |s: &GameState| {
        let district = s
            .districts()
            .get(s.board().district(PlotId::new(3497)).unwrap())
            .unwrap();
        economy::actions::pillageable_building(r, s.cities().get(city).unwrap(), district)
    };
    // Intact control. The save records damage but no cause or attack order.
    assert_eq!(next(w.state()), Some(chancery.kind));
    assert_eq!(economy::city_yields(r, w.state(), city).science, 5700);
    w.pillage_building(city, chancery.kind);
    assert_eq!(next(w.state()), Some(consulate.kind));
    let credit = d["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|c| c["chancery_credit"].as_i64())
        .unwrap();
    assert_eq!(
        economy::city_production_cost_hundredths(
            r,
            w.state(),
            w.state().cities().get(city).unwrap(),
            crate::state::ProductionItem::RepairBuilding(chancery.kind)
        ),
        (chancery.cost - credit as i32) * 100
    );
    let bonus = modifiers::sum_i32(
        r,
        w.state(),
        TargetKind::Player,
        Channel::InfluencePerTurn,
        &EvalContext::for_player(actor),
    );
    assert_eq!(
        i32::from(r.governments[c6_core::GovernmentKind::DigitalDemocracy.index()].influence)
            + bonus,
        d["base_influence"]
    );
    sources::followers(d, w);
    sources::points(d, w);
    sources::production(d, w);
    sources::trade(d, w);
    growth::balances(d, w.state());
    growth::borders(d, w.state());
    let mut faith = 0;
    let mut science = 0;
    let mut city_ticks = 0;
    let mut whole = 0;
    let total = economy::treasury::budget(r, w.state(), actor, |cid, output| {
        let q = w.state().cities().get(cid).unwrap().plot.index();
        let e = d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["plot"] == q)
            .unwrap();
        assert_eq!(output.income.science / 256, e["Science"]["203"], "{q}");
        assert_eq!(output.income.culture / 256, e["Culture"]["203"], "{q}");
        assert_eq!(output.income.faith / 256, e["Faith"]["203"], "{q}");
        assert_eq!(output.food_q8 / 256, e["Food"]["203"], "{q}");
        assert_eq!(output.production_q8 / 256, e["Production"]["203"], "{q}");
        assert_eq!(output.income.gold / 256, e["Gold"]["203"], "{q}");
        faith += output.income.faith;
        science += output.income.science;
        city_ticks += output.income.culture;
        whole += output.income.culture / 256;
    })
    .total;
    assert_eq!(faith, 112816);
    assert_eq!(total.faith, faith + 9 * 256);
    assert_eq!(
        total.faith / 256,
        d["turns"].as_array().unwrap().last().unwrap()["stats"]["Faith"]
    );
    assert_eq!(science, 137960);
    assert_eq!(total.science, science + science * 20 / 100);
    assert_eq!(
        total.science / 256,
        d["turns"].as_array().unwrap().last().unwrap()["stats"]["Science"]
    );
    treasury::check(d, w.state());
    let total = total.culture;
    assert_eq!(whole, 1267);
    assert_eq!(city_ticks, 326474);
    assert_eq!(total, city_ticks + city_ticks * 20 / 100);
    assert_eq!(
        total / 256,
        d["turns"].as_array().unwrap().last().unwrap()["stats"]["Culture"]
            .as_i64()
            .unwrap()
    );
}

#[test]
fn pillage_uses_location_and_definition_order() {
    let r = stock_rules();
    let (mut state, _, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    district.kind = c6_core::DistrictKind::Campus;
    district.plot = PlotId::new(42);
    district.max_hp = 0;
    w.claim_plot_for_city(city, district.plot);
    w.insert_district(district);
    let target = |s: &GameState| {
        economy::actions::pillageable_building(r, s.cities().get(city).unwrap(), &district)
    };
    // There is no fallback to the home district for an unplaced building.
    w.add_city_building(city, BuildingKind::University);
    assert_eq!(target(w.state()), None);
    economy::create_building(&mut w, city, BuildingKind::Library);
    assert_eq!(target(w.state()), Some(BuildingKind::Library));
    // A location is authoritative even if the district definition differs.
    // Reverse insertion order for two equal-cost buildings.
    assert_eq!(
        r.building(BuildingKind::Library).cost,
        r.building(BuildingKind::Barracks).cost
    );
    w.add_city_building(city, BuildingKind::Barracks);
    w.edit_city(city, |c| {
        c.building_plots
            .push((BuildingKind::Barracks, district.plot))
    });
    let first = [BuildingKind::Library, BuildingKind::Barracks]
        .into_iter()
        .min_by_key(|&b| r.building(b).collection_index)
        .unwrap();
    assert_eq!(target(w.state()), Some(first));
    w.pillage_building(city, first);
    assert_eq!(
        target(w.state()),
        Some(if first == BuildingKind::Library {
            BuildingKind::Barracks
        } else {
            BuildingKind::Library
        })
    );
}
