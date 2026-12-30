use super::*;
use crate::state::intelligence::{Contact, Gossip, Occurrence};
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_rules::Era;

#[test]
#[ignore = "requires GOTM 222 pair, ratings with global construction and district serials"]
fn gotm_222_capital_construction_news() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let districts = read("C6_GOTM_222_DISTRICTS");
    let actions = &ratings["actions"];
    assert_eq!(ratings["opening"]["global_construction"]["units"], 0);
    assert_eq!(ratings["opening"]["global_construction"]["buildings"], 0);
    assert_eq!(ratings["global_construction"]["units"], 0);
    assert_eq!(ratings["global_construction"]["buildings"], 573);
    assert_eq!(ratings["global_construction"]["markets"], 15);
    assert_eq!(actions["training"], 0);
    assert_eq!(ratings["civilian_costs"]["settler"][0], 5);
    let capital = report(&pair, &pair["cities"][0]);
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let leader = r.leader(Some(Leader::Shaka)).unwrap();
    crate::traits::initialize(&mut w, actor, leader);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(1578),
        String::new(),
    );
    // Start the private archive. No observer needs access to these events.
    w.edit_intelligence(|intel| {
        intel.record(
            PlayerId::new(1),
            actor,
            Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
    for n in [1651, 1653, 1654] {
        let plot = PlotId::new(n);
        if w.state().board().city_owner(plot) != Some(city) {
            w.claim_plot_for_city(city, plot);
        }
    }
    let plot = PlotId::new(1654);
    let ikanda = ProductionItem::District {
        kind: leader.district(DistrictKind::Encampment),
        plot,
    };
    for t in 1..=114 {
        w.set_turn(t);
        policies::discoveries(&mut w, actor, t);
        let finish = |w: &mut crate::WorldMut<'_>, item| economy::complete_item(w, city, item);
        match t {
            // Supply one current-era Archer to exercise the global gate.
            // The save does not date or locate the three Archer trainings.
            44 => finish(&mut w, ProductionItem::Unit(UnitKind::Archer)),
            45 => finish(
                &mut w,
                ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: PlotId::new(1651),
                },
            ),
            50 => w.player_mut(actor).unwrap().set_era(Era::Classical),
            71 => finish(
                &mut w,
                ProductionItem::District {
                    kind: DistrictKind::CommercialHub,
                    plot: PlotId::new(1653),
                },
            ),
            77 => finish(&mut w, ProductionItem::Building(BuildingKind::Library)),
            78 => w.player_mut(actor).unwrap().set_era(Era::Medieval),
            87 | 91 => {
                // Supply training as one source of each recorded creation.
                w.edit_city(city, |c| c.population = 7);
                finish(&mut w, ProductionItem::Unit(UnitKind::Settler));
            }
            98 => {
                assert_eq!(capital["Population"]["98"], 6);
                assert_eq!(capital["DistrictsConstructed"]["98"], 3);
                assert!(economy::can_produce(r, w.state(), city, ikanda).is_err());
                // The fifth building's identity is a controlled input.
                finish(&mut w, ProductionItem::Building(BuildingKind::Market));
            }
            99..=102 => {
                if t == 99 {
                    w.edit_city(city, |c| {
                        c.population = num(&capital["Population"]["99"]) as u16
                    });
                    order(&mut w, city, ikanda);
                }
                let id = w.state().board().district(plot).unwrap();
                let d = w.state().districts().get(id).unwrap();
                assert!(!d.completed);
                assert_eq!(d.construction_cost, 80);
                assert_eq!(districts["1654"]["cost"], d.construction_cost);
                assert_eq!(
                    capital["DistrictsConstructed"][t.to_string()],
                    w.state().cities().get(city).unwrap().districts.len()
                );
                let gain = num(&capital["Production"][t.to_string()]) as i32;
                assert_eq!(
                    economy::credit_production(&mut w, city, gain * 100),
                    (t == 102).then_some(ikanda)
                );
            }
            114 => finish(&mut w, ProductionItem::Building(BuildingKind::University)),
            _ => {}
        }
    }
    let mut settlers = Vec::new();
    let mut structures = Vec::new();
    for event in w.state().intelligence().occurrences() {
        let Occurrence::Incident(item) = event else {
            continue;
        };
        if item.subject != actor {
            continue;
        }
        match item.kind {
            Gossip::Trained(k) => panic!("unexpected training news for {k:?}"),
            Gossip::Settler(_) => settlers.push(item.turn),
            Gossip::District(_, kind) => {
                structures.push(serde_json::json!([item.turn, r.district(kind).key]))
            }
            Gossip::Building(_, crate::state::works::Venue::Building(kind)) => {
                structures.push(serde_json::json!([item.turn, r.building(kind).key]))
            }
            _ => {}
        }
    }
    assert_eq!(
        serde_json::json!(settlers).as_array().unwrap()[..],
        actions["settlers"].as_array().unwrap()[2..4]
    );
    assert_eq!(
        structures,
        actions["capital_structures"].as_array().unwrap()[..3]
    );
}
