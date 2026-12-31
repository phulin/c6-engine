use super::*;

#[test]
fn stock_buildings_enforce_alternative_prerequisites_and_wonders_check_terrain() {
    use c6_sim::state::ProductionItem::{Building, District, Wonder};
    let rules = stock_rules();
    assert_eq!(
        (
            rules.districts.len(),
            rules.buildings.len(),
            rules.wonders.len()
        ),
        (35, 82, 53)
    );
    let hippodrome = rules
        .districts
        .iter()
        .find(|d| d.key == "hippodrome")
        .unwrap();
    assert_eq!(
        hippodrome.replaces,
        Some(DistrictKind::EntertainmentComplex)
    );
    let building = |key| rules.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(3),
            },
        );
        w.add_city_building(city, building("stable"));
        w.set_terrain(plot(1), Terrain::Desert, false);
        for t in &rules.techs {
            w.grant_tech(A, t.kind);
        }
        city
    });
    let can = |item| {
        sim.validate(
            A,
            &Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }),
        )
        .is_ok()
    };
    assert!(!can(Building(BuildingKind::Barracks)));
    assert!(can(Building(building("armory"))));
    assert!(!can(Building(building("ordu"))));
    let pyramids = Wonder {
        kind: WonderKind::Pyramids,
        plot: plot(1),
    };
    assert!(can(pyramids));
    assert!(!can(Wonder {
        kind: WonderKind::Pyramids,
        plot: plot(2)
    }));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .any(|item| item == pyramids)
    );
}

#[test]
fn production_candidates_match_validation_including_unlocked_uniques() {
    use c6_sim::state::ProductionItem::Unit;
    let r = stock_rules();
    let unique = r
        .units
        .iter()
        .find(|u| u.key == "sumerian_war_cart")
        .unwrap()
        .kind;
    for unlocked in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            if unlocked {
                w.grant_unique_unit_index(A, unique.index());
            }
            found(w, A, 2)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let candidates = view.iter_producible_items(city).collect::<Vec<_>>();
        assert_eq!(candidates.contains(&Unit(unique)), unlocked);
        for def in &r.units {
            let item = Unit(def.kind);
            let legal = economy::can_produce(sim.state(), city, item).is_ok();
            assert_eq!(
                candidates.iter().filter(|&&i| i == item).count(),
                usize::from(legal),
                "{}",
                def.key
            );
        }
    }
}


#[test]
fn production_enumeration_matches_exhaustive_district_territory_and_wonder_ring_order() {
    use c6_sim::state::ProductionItem::{District, Wonder};
    let rules = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        w.set_city_population(city, 12);
        w.set_terrain(plot(2), Terrain::Coast, false);
        for t in &rules.techs {
            w.grant_tech(A, t.kind);
        }
        for c in &rules.civics {
            w.grant_civic(A, c.kind);
        }
        city
    });
    for reserved in [false, true] {
        if reserved {
            let item = District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            };
            sim.execute(
                A,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                }),
            )
            .unwrap();
        }
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        let valid = |item: &c6_sim::state::ProductionItem| {
            economy::can_produce(sim.state(), city, *item).is_ok()
        };
        let mut expected = Vec::new();
        for d in &rules.districts {
            expected.extend(
                c.territory
                    .iter()
                    .map(|&plot| District { kind: d.kind, plot })
                    .find(valid),
            );
        }
        assert_eq!(
            economy::district_sites(sim.state(), c, v.player()).collect::<Vec<_>>(),
            expected
        );
        assert!(
            expected
                .iter()
                .any(|item| matches!(item,District{kind,..} if *kind==DistrictKind::Campus))
        );
        for w in &rules.wonders {
            let kind = w.kind;
            let legal = sim
                .state()
                .board()
                .geometry()
                .city_plots(c.plot)
                .filter(|&plot| valid(&Wonder { kind, plot }));
            assert!(
                v.own_city(city)
                    .into_iter()
                    .flat_map(|c| c6_sim::economy::wonder_plots(sim.state(), c, v.player(), kind))
                    .eq(legal)
            );
            expected.extend(
                v.own_city(city)
                    .into_iter()
                    .flat_map(|c| c6_sim::economy::wonder_plots(sim.state(), c, v.player(), kind))
                    .next()
                    .map(|plot| Wonder { kind, plot }),
            );
        }
        let actual = v
            .iter_producible_items(city)
            .filter(|i| matches!(i, District { .. } | Wonder { .. }))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        let other = PlayerView::from_simulator(&sim, B).unwrap();
        assert!(other.iter_producible_items(city).next().is_none());
        assert!(other.iter_city_construction(city).next().is_none());
    }
}
