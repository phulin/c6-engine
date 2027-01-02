use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_rules::{Era, Feature};
use c6_sim::state::ProductionItem;

pub(super) fn district(
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::DistrictKind,
    x: u32,
) -> c6_core::DistrictId {
    economy::complete_item(
        w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(x),
        },
    );
    w.state().board().district(plot(x)).unwrap()
}

#[test]
fn mohenjo_daro_changes_water_housing_without_granting_physical_freshwater() {
    scenario(&[Major, Major, Minor], |w| {
        w.set_terrain(plot(9), Terrain::Coast, false);
        w.set_terrain(plot(15), Terrain::Coast, false);
        w.set_feature(plot(15), Feature::Lake);
        w.recompute_fresh_water();
        let towns = [2, 8, 14].map(|x| found(w, A, x));
        let housing = |w: &WorldMut<'_>| towns.map(|id| economy::city_housing(w.state(), id));
        let before = housing(w);
        effect(w, C, CityState::MohenjoDaro);
        assert_eq!(housing(w), [before[0] + 3, before[1] + 2, before[2]]);
        assert!(!w.state().board().has_fresh_water(plot(2)));
        let id = district(w, towns[0], DistrictKind::Aqueduct, 3);
        assert_eq!(housing(w)[0], before[0] + 5);
        w.add_envoys(B, C, 3);
        assert_eq!(housing(w)[0], before[0] + 4);
        w.set_district_pillaged(id, true);
        assert_eq!(housing(w)[0], before[0]);
    });
}

#[test]
fn auckland_uses_player_era_and_coast_terrain_including_lakes() {
    scenario(&[Major, Major, Minor], |w| {
        found(w, A, 3);
        for x in [2, 4] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_feature(plot(2), Feature::Lake);
        w.set_terrain(plot(5), Terrain::Ocean, false);
        let output = |w: &WorldMut<'_>| {
            [2, 4, 5].map(|x| economy::plot_yields(w.state(), plot(x), Some(A)).production)
        };
        let baseline = output(w);
        effect(w, C, CityState::Auckland);
        w.set_world_era(Era::Industrial);
        assert_eq!(
            output(w),
            [baseline[0] + 100, baseline[1] + 100, baseline[2]]
        );
        w.set_era(A, Era::Industrial);
        assert_eq!(
            output(w),
            [baseline[0] + 200, baseline[1] + 200, baseline[2]]
        );
    });
}

#[test]
fn nan_madol_counts_the_center_and_each_operating_coastal_district_once() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 3);
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.set_terrain(plot(5), Terrain::Coast, false);
        let port = district(w, home, DistrictKind::Harbor, 4);
        district(w, home, DistrictKind::Campus, 2);
        let culture = |w: &WorldMut<'_>| economy::city_yields(w.state(), home).culture;
        effect(w, C, CityState::NanMadol);
        let with = culture(w);
        w.add_envoys(B, C, 3);
        let base = culture(w);
        assert_eq!(with, base + 400);
        w.remove_envoys(B, C, 1);
        w.set_district_pillaged(port, true);
        assert_eq!(culture(w), base + 200);

        // A new coastline does not refresh an existing Nan Madol grant.
        w.set_lowland(plot(1), c6_sim::state::climate::Lowland::OneMeter);
        w.submerge_lowland(plot(1));
        w.set_terrain(plot(1), Terrain::Coast, false);
        assert_eq!(culture(w), base + 200);
        w.add_envoys(B, C, 1);
        w.remove_envoys(B, C, 1);
        assert_eq!(culture(w), base + 400);
    });
}

#[test]
fn mitla_and_muscat_require_functioning_districts() {
    scenario(&[Major, Major, Minor, Minor], |w| {
        let home = found(w, A, 3);
        effect(w, C, CityState::Mitla);
        effect(w, PlayerId::new(3), CityState::Muscat);
        let output = |w: &WorldMut<'_>| {
            (
                economy::city_net_amenities(w.state(), home),
                Evaluation::for_city(w.state(), home)
                    .sum_i32(TargetKind::City, Channel::GrowthPercent),
            )
        };
        let (a, g) = output(w);
        let campus = district(w, home, DistrictKind::Campus, 2);
        let market = district(w, home, DistrictKind::CommercialHub, 4);
        assert_eq!(output(w), (a + 1, g + 15));
        w.set_district_pillaged(campus, true);
        assert_eq!(output(w), (a + 1, g));
        w.set_district_pillaged(market, true);
        assert_eq!(output(w), (a, g));
        let rounding = |w: &WorldMut<'_>| w.state().cities().get(home).unwrap().growth_rounding_q8;
        assert_eq!(rounding(w), -1);
        w.set_district_pillaged(campus, false);
        w.set_district_pillaged(campus, true);
        w.set_district_pillaged(campus, true);
        assert_eq!(rounding(w), -2);
    });
}

#[test]
fn cardiff_offsets_local_demand_before_fuel_and_loses_pillaged_buildings() {
    let r = stock_rules();
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 3);
        let other = found(w, A, 8);
        effect(w, C, CityState::Cardiff);
        for kind in [
            BuildingKind::ResearchLab,
            r.buildings
                .iter()
                .find(|b| b.key == "stock_exchange")
                .unwrap()
                .kind,
        ] {
            w.add_city_building(home, kind);
        }
        w.add_city_building(other, BuildingKind::ResearchLab);
        let supply = |w: &mut WorldMut<'_>| {
            economy::power::settle(w, A);
            [home, other].map(|id| w.state().cities().get(id).unwrap().power_supplied)
        };
        assert_eq!(supply(w), [0, 0]);
        for (n, k) in [
            BuildingKind::Lighthouse,
            BuildingKind::Shipyard,
            r.buildings
                .iter()
                .find(|b| b.key == "seaport")
                .unwrap()
                .kind,
        ]
        .into_iter()
        .enumerate()
        {
            w.add_city_building(home, k);
            assert_eq!(supply(w), [2 * (n as u16 + 1), 0]);
        }
        w.pillage_building(home, BuildingKind::Shipyard);
        assert_eq!(supply(w), [4, 0]);
    });
}

#[test]
fn mexico_city_extends_regional_yields_and_power_from_the_district() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        let near = found(w, A, 12);
        let far = found(w, A, 13);
        let site = district(w, home, DistrictKind::IndustrialZone, 3);
        w.add_city_building(home, BuildingKind::Factory);
        for id in [near, far] {
            w.add_city_building(id, BuildingKind::ResearchLab);
        }
        let production =
            |w: &WorldMut<'_>| [near, far].map(|id| economy::city_yields(w.state(), id).production);
        let [p, q] = production(w);
        effect(w, C, CityState::MexicoCity);
        // The receiving city is one amenity short, reducing the factory by 10%.
        assert_eq!(production(w), [p + 270, q]);
        w.add_city_building(home, BuildingKind::CoalPowerPlant);
        w.set_strategic_stock(A, c6_core::ResourceKind::Coal, 10);
        let supply = |w: &mut WorldMut<'_>| {
            economy::power::settle(w, A);
            [near, far].map(|id| w.state().cities().get(id).unwrap().power_supplied)
        };
        assert_eq!(supply(w), [3, 0]);
        w.set_district_extra_regional_range(site, 3);
        assert_eq!(supply(w), [3, 3]);
        w.add_envoys(B, C, 3);
        assert_eq!(supply(w), [3, 0]);
    });
}

#[test]
fn antananarivo_caps_claimed_people_at_thirty_percent_empire_wide() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 3);
        effect(w, C, CityState::Antananarivo);
        let pct = |w: &WorldMut<'_>| {
            Evaluation::for_player(w.state(), A)
                .sum_yields(TargetKind::Player, Channel::LocalYieldPercent)
                .culture
        };
        let local = economy::city_yields(w.state(), home).culture;
        for n in 0..20 {
            w.record_great_person_past(c6_sim::state::great_people::Past {
                cost: 0,
                person: c6_rules::great_people::IndividualId(n),
                turn: 1,
                recipient: match n {
                    0 => None,
                    1 => Some((B, UnitId::new(1))),
                    _ => Some((A, UnitId::new(n.into()))),
                },
            });
            assert_eq!(pct(w), (2 * i32::from(n.saturating_sub(1))).min(30));
        }
        assert_eq!(economy::city_yields(w.state(), home).culture, local);
    });
}

#[test]
fn mexico_city_stretches_zoo_and_aquarium_ranges_independently() {
    let r = stock_rules();
    for (building, range) in [("zoo", 6), ("aquarium", 9)] {
        let b = r.buildings.iter().find(|b| b.key == building).unwrap();
        scenario(&[Major, Major, Minor], |w| {
            let home = found(w, A, 2);
            let dest = found(w, A, 3 + range + 3);
            if building == "aquarium" {
                w.set_terrain(plot(3), Terrain::Coast, false);
            }
            let source = district(w, home, b.district, 3);
            w.add_city_building(home, b.kind);
            let amenities = |w: &WorldMut<'_>| economy::city_net_amenities(w.state(), dest);
            let base = amenities(w);
            effect(w, C, CityState::MexicoCity);
            assert_eq!(amenities(w), base + 1);
            // XP2 checks the regional building's own pillage flag.
            w.set_district_pillaged(source, true);
            assert_eq!(amenities(w), base + 1);
            w.set_district_pillaged(source, false);
            w.pillage_building(home, b.kind);
            assert_eq!(amenities(w), base);
        });
    }
}
