use super::*;
use c6_rules::Feature;
use c6_sim::{
    BuilderAction,
    progression::{culture::city_tourism_per_turn, parks::appeal},
};
use c6_state::ProductionItem::{self, District};

fn vietnam(w: &mut WorldMut<'_>, seat: PlayerId) {
    let (r, i) = stock_rules();
    let leader = Leader::LadyTrieu;
    let mut p = w.player_mut(seat).unwrap();
    p.set_leader(Some(leader));
    p.unique_districts_mut().insert(
        r.leader(Some(leader))
            .unwrap()
            .district(i.encampment)
            .index(),
    );
}

fn finish(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(
        stock_rules().0,
        w,
        &SimRuntime::rebuild(w.state()),
        city,
        item,
    );
}

// GOTM 218. The city summary in 771432 records these centers first under
// seat 2 and subsequently seat 0. Each district still has the woods found
// at its site in 769830. Replay only those sites and the ownership change.
#[test]
fn gotm218_specialty_woods_survive_transfer_to_indonesia() {
    let (r, i) = stock_rules();
    for (center, site, kind, terrain) in [
        (3636, 3552, i.holy_site, Terrain::Plains),
        (3464, 3632, i.campus, Terrain::Plains),
        (3629, 3546, i.theater_square, Terrain::Grassland),
        (2214, 2130, i.theater_square, Terrain::Grassland),
    ] {
        let mut state = GameState::new(
            1,
            1,
            500,
            Board::new(84, 54, true, terrain),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for _ in 0..3 {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                84 * 54,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                i.chiefdom,
            ));
        }
        w.player_mut(A).unwrap().set_leader(Some(Leader::Gitarja));
        vietnam(&mut w, C);
        let home = PlotId::new(center);
        let plot = PlotId::new(site);
        if center == 3464 {
            w.set_terrain(home, Terrain::Desert, true);
            w.set_resource(home, i.iron);
        }
        if center == 2214 {
            w.set_feature(home, Feature::Woods);
        }
        let settler = spawn_at(&mut w, C, i.settler, home);
        let city =
            lifecycle::apply_found_city(r, i, &mut w, C, settler, home, format!("City {center}"));
        w.claim_plot_for_city(city, plot);
        w.set_feature(plot, Feature::Woods);
        let def = r.district(kind);
        let mut p = w.player_mut(C).unwrap();
        p.insert_tech(i.mining);
        if let Some(t) = def.prereq_tech {
            p.insert_tech(t);
        }
        if let Some(c) = def.prereq_civic {
            p.insert_civic(c);
        }
        let item = District { kind, plot };
        economy::can_produce(r, w.state(), city, item).unwrap();
        // Ordinary placement on the same plot with Mining clears the woods.
        let mut control = w.state().clone();
        let mut control_log = DeltaLog::new();
        let mut ordinary = control.world_mut(&mut control_log);
        ordinary.player_mut(C).unwrap().set_leader(None);
        finish(&mut ordinary, city, item);
        assert_eq!(ordinary.state().board().feature(plot), Feature::None);
        finish(&mut w, city, item);
        assert_eq!(w.state().board().feature(plot), Feature::Woods);
        if kind == i.campus {
            finish(&mut w, city, ProductionItem::Building(i.library));
            assert!(
                economy::building_output(r, w.state(), city, i.library)
                    .unwrap()
                    .culture
                    > 0
            );
        }
        w.transfer_city(city, A);
        let b = w.state().board();
        assert_eq!(b.feature(plot), Feature::Woods);
        assert_eq!(b.owner(plot), Some(A));
        assert_eq!(b.city_owner(plot), Some(city));
        let d = w
            .state()
            .districts()
            .get(b.district(plot).unwrap())
            .unwrap();
        assert!(d.completed && d.kind == kind && d.city == city);
        if kind == i.campus {
            assert_eq!(
                economy::building_output(r, w.state(), city, i.library)
                    .unwrap()
                    .culture,
                0
            );
        }
    }
}

#[test]
fn vietnam_requires_vegetation_only_for_land_specialties_and_retains_it_without_removal_tech() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        let city = found(w, A, 3);
        found(w, B, 18);
        let site = plot(4);
        let valid = |w: &WorldMut<'_>, kind| {
            economy::valid_district_terrain(
                r,
                w.state(),
                w.state().cities().get(city).unwrap(),
                w.state().players().get(A).unwrap(),
                r.district(kind),
                site,
            )
            .is_ok()
        };
        assert!(!valid(w, i.campus));
        for feature in [Feature::Woods, Feature::Rainforest, Feature::Marsh] {
            w.set_feature(site, feature);
            assert!(valid(w, i.campus));
        }
        w.set_feature(site, Feature::Floodplains);
        assert!(!valid(w, i.campus));
        w.set_feature(site, Feature::None);
        w.set_terrain(site, Terrain::Coast, false);
        assert!(valid(w, i.harbor));
    });
}

#[test]
fn medieval_faires_enables_planting_and_old_growth_appeal_once() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        found(w, A, 3);
        found(w, B, 18);
        let builder = spawn(w, A, i.builder, 4);
        let can = |w: &WorldMut<'_>| {
            economy::actions::prepare_builder_action(
                r,
                w.state(),
                A,
                builder,
                BuilderAction::PlantForest,
            )
            .is_ok()
        };
        w.set_feature(plot(2), Feature::Woods);
        let old = |w: &WorldMut<'_>| appeal(r, w.state(), plot(2));
        let before = old(w);
        assert!(!can(w));
        w.player_mut(A).unwrap().insert_civic(i.c_medieval_faires);
        assert!(can(w));
        assert_eq!(old(w), before + 1);
        w.player_mut(A)
            .unwrap()
            .insert_civic(r.forest_planting.unwrap());
        assert_eq!(old(w), before + 1);
    });
}

#[test]
fn thanh_on_open_ground_uses_no_population_slot_and_converts_adjacency_at_flight() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        vietnam(w, A);
        let city = found(w, A, 3);
        found(w, B, 18);
        w.player_mut(A).unwrap().insert_tech(i.bronze_working);
        w.set_feature(plot(4), Feature::Woods);
        finish(
            w,
            city,
            District {
                kind: i.campus,
                plot: plot(4),
            },
        );
        w.claim_plot_for_city(city, plot(5));
        let kind = r
            .leader(Some(Leader::LadyTrieu))
            .unwrap()
            .district(i.encampment);
        let item = District {
            kind,
            plot: plot(5),
        };
        economy::can_produce(r, w.state(), city, item).unwrap();
        finish(w, city, item);
        assert_eq!(
            economy::district_capacity(r, w.state(), w.state().cities().get(city).unwrap()).used,
            1
        );
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), kind, plot(5)).culture,
            200
        );
        let tourism = |w: &WorldMut<'_>| city_tourism_per_turn(r, w.state(), city).unwrap();
        let before = tourism(w);
        w.player_mut(A).unwrap().insert_tech(i.flight);
        assert_eq!(tourism(w), before + 2);
        let adjacent = w.state().board().district(plot(4)).unwrap();
        w.edit_district(adjacent, |d| d.pillaged = true);
        assert_eq!(tourism(w), before);
    });
}
