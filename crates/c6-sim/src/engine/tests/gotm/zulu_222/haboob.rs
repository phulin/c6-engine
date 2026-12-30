use super::*;
use crate::{
    GameEvent,
    disasters::{resume_with_wind, start_weather_at, wind_options},
};
use c6_core::BuildingKind;

fn read(key: &str) -> Value {
    serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with storm history"]
fn gotm_222_haboob_notices() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let dust = &ratings["actions"]["dust"];
    assert_eq!(dust["damage"], serde_json::json!([5, 2, 0, 24]));
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Synthetic exploration. The Campus at 1062 was crossed in transit.
    // Each of the other players knows a neighbor of just one endpoint.
    for (id, q) in [840, 1062, 986, 1279].into_iter().enumerate() {
        w.update_player_sight(PlayerId::new(id as u32), |v, _, _| {
            v.discovered.insert(q);
        });
    }
    let mut fertility = 0;
    for (j, path) in [
        &[][..],
        &[1279, 1205, 1130, 1131, 1132, 1059, 985],
        &[1060, 1061, 1062, 988, 915],
    ]
    .into_iter()
    .enumerate()
    {
        let mut events = vec![];
        w.set_turn(130 + j as u32);
        let center = PlotId::new(num(&dust["centers"][j]));
        if j == 0 {
            start_weather_at(&mut w, c6_rules::weather::STORMS[3], center);
            events.extend(w.runtime_mut().take_events());
        } else {
            // Supply a legal route consistent with the saved first-hit order.
            // The save does not carry individual wind draws.
            let mut path = path.iter();
            resume_with_wind(&mut w, |w, p, preview| {
                let b = w.state().board();
                let mut options = wind_options(b, p, preview);
                if preview {
                    return Some(options.next().unwrap().0);
                }
                let next = PlotId::new(*path.next()?);
                Some(
                    options
                        .find(|&(d, _)| b.geometry().neighbor(p, d) == Some(next))
                        .unwrap()
                        .0,
                )
            });
            events.extend(w.runtime_mut().take_events());
            assert!(path.next().is_none());
        }
        let history = w.state().climate().disasters.history[0];
        assert_eq!(history.current, center);
        assert!(history.direction.is_some());
        let notices: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                GameEvent::WeatherNotice {
                    recipient,
                    history: 0,
                    event,
                } => Some((*recipient, *event)),
                _ => None,
            })
            .collect();
        let mut today = history;
        today.fertility_added -= fertility;
        fertility = history.fertility_added;
        if j == 2 {
            today.direction = None;
        }
        assert_eq!(notices, [(PlayerId::new([3, 2, 0][j]), today)]);
    }
    let storm = &w.state().climate().disasters.storms[0];
    assert!(!storm.active);
    assert_eq!(
        dust["affected"],
        serde_json::json!(storm.affected.iter().map(|p| p.index()).collect::<Vec<_>>())
    );
}

#[test]
#[ignore = "requires GOTM 222 city yields and ratings with University completions"]
fn gotm_222_haboob_university_loss_and_repair_control() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let actions = &ratings["actions"];
    assert_eq!(
        actions["universities"],
        serde_json::json!([[114, 1578], [117, 1798], [117, 1064]])
    );
    assert_eq!(ratings["newton"], 127);
    for t in [114, 117] {
        let stats = &pair["turns"][t - 1]["stats"];
        assert_eq!(stats["Faith"], 0);
        assert!(num(&stats["Gold"]) < 1000);
    }
    let c = &pair["cities"][4];
    assert_eq!(c["plot"], 1064);
    assert_eq!(c["founded"], 106);
    let record = report(&pair, c);
    assert_eq!(record["BuildingsConstructed"]["117"], 0);
    assert_eq!(record["BuildingsConstructed"]["118"], 2);
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(1578),
        String::new(),
    );
    w.set_turn(106);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(1064),
        String::new(),
    );
    let plot = PlotId::new(1062);
    w.claim_plot_for_city(city, plot);
    for row in actions["discoveries"]["TechsAcquired"].as_array().unwrap() {
        if num(&row[0]) <= 106 {
            let k = r
                .techs
                .iter()
                .find(|d| u32::from(d.collection_index) == num(&row[1]))
                .unwrap()
                .kind;
            w.player_mut(actor).unwrap().techs.insert(k.index());
        }
    }
    // Supply the Campus, policy window, happiness bands and both building
    // completions. Neither the harvest sequence nor the damage rolls survive.
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "natural_philosophy")
        .unwrap()
        .kind;
    w.player_mut(actor)
        .unwrap()
        .active_policies_mut()
        .push(card);
    w.set_turn(114);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Campus,
            plot,
        },
    );
    let repair = ProductionItem::RepairBuilding(BuildingKind::University);
    for t in [
        115, 117, 118, 128, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140,
    ] {
        w.set_turn(t);
        let key = t.to_string();
        match t {
            117 => {
                for (b, price) in [
                    (BuildingKind::Library, 36000),
                    (BuildingKind::University, 100000),
                ] {
                    let item = ProductionItem::Building(b);
                    assert!(economy::can_produce(r, w.state(), city, item).is_ok());
                    assert_eq!(
                        economy::gold_purchase_cost_hundredths(r, w.state(), city, item),
                        Some(price)
                    );
                    economy::complete_item(&mut w, city, ProductionItem::Building(b));
                }
                continue;
            }
            128 => {
                w.retire_person(actor, c6_rules::great_people::actions::Legacy::Universities);
                continue;
            }
            132 => {
                let s = w.state();
                let district = s
                    .districts()
                    .iter()
                    .find(|(_, d)| d.plot == plot)
                    .unwrap()
                    .1;
                let kind = economy::actions::pillageable_building(
                    r,
                    s.cities().get(city).unwrap(),
                    district,
                )
                .unwrap();
                assert_eq!(kind, BuildingKind::University);
                crate::progression::government::pillage_building(&mut w, city, kind);
            }
            134 => {
                order(&mut w, city, repair);
                assert_eq!(w.state().cities().get(city).unwrap().queue[0].cost, 6300);
            }
            _ => {}
        }
        w.edit_city(city, |c| {
            c.population = num(&record["Population"][&key]) as u16
        });
        let net = economy::city_net_amenities(r, w.state(), city);
        let target = match t {
            115 | 118 => 5,
            132 | 133 => 0,
            _ => 3,
        };
        w.edit_city(city, |c| c.luxury_amenities += (target - net) as i16);
        assert_eq!(
            record["Science"][&key],
            economy::city_output_whole(r, w.state(), city)[3],
            "T{t}"
        );
        if (134..140).contains(&t) {
            let gain = num(&record["Production"][&key]) as i32 * 100;
            assert_eq!(
                economy::credit_production(&mut w, city, gain),
                (t == 139).then_some(repair)
            );
        }
    }
}
