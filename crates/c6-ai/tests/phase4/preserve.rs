use super::*;
use c6_core::{BuildingKind, DistrictKind, Yields};
use c6_core::{CivicKind, ImprovementKind};
use c6_rules::{DistrictCost, DistrictRole, Feature, GovernorKind, GovernorPromotion};
use c6_sim::progression::{culture, parks};
use c6_sim::state::ProductionItem::{self, Building, District};

fn kind(key: &str) -> DistrictKind {
    stock_rules()
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn at(x: u32) -> ProductionItem {
    District {
        kind: kind("preserve"),
        plot: plot(x),
    }
}
fn finish(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}
fn plot_output(w: &WorldMut<'_>, x: u32) -> Yields {
    economy::plot_yields(stock_rules(), w.state(), plot(x), Some(A))
}

#[test]
fn preserve_is_a_specialty_district_at_game_progress_price_and_bombs_vacant_land_only() {
    let r = stock_rules();
    let d = r.district(kind("preserve"));
    assert_eq!(
        (d.kind.index(), d.collection_index, d.role),
        (30, 34, DistrictRole::Preserve)
    );
    assert!(r.congress_districts().any(|k| k == d.kind));
    assert_eq!(
        (d.cost, d.pricing, d.city_strength, d.plunder_amount),
        (54, DistrictCost::Progress, 0, 50)
    );
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, B, 9);
        w.claim_plot_for_city(city, plot(5));
        w.claim_plot_for_city(other, plot(6));
        let can = |w: &WorldMut<'_>, item| economy::can_produce(r, w.state(), city, item).is_ok();
        assert!(!can(w, at(5)));
        w.edit_player_facts(A, |facts| facts.civics.insert(CivicKind::Mysticism.index()));
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(c6_core::TechKind::Writing.index())
        });
        assert!(!can(w, at(4)));
        assert!(can(w, at(5)));
        w.set_terrain(plot(5), Terrain::Coast, false);
        assert!(!can(w, at(5)));
        w.set_terrain(plot(5), Terrain::Grassland, true);
        assert!(can(w, at(5)));
        let ring = w.state().board().geometry().neighbors_raw(plot(5));
        finish(w, city, at(5));
        for p in ring {
            assert_eq!(
                w.state().board().city_owner(p),
                Some(if p == plot(6) { other } else { city })
            );
        }
        let campus = District {
            kind: DistrictKind::Campus,
            plot: plot(2),
        };
        assert!(!can(w, campus));
        w.edit_city(city, |c| c.population = 4);
        assert!(can(w, campus));
        assert!(!can(w, at(5)));
        w.claim_plot_for_city(city, plot(1));
        assert!(!can(w, at(1)));
        city
    });
    let choices = economy::citizens::managed_plots(r, sim.state(), A, city).unwrap();
    assert!(!choices.iter().any(|p| p.plot == plot(5)));
    assert_eq!(
        economy::district_adjacency_yields(r, sim.state(), d.kind, plot(5)),
        Yields::ZERO
    );
}

#[test]
fn appeal_housing_uses_each_district_table_and_excludes_pillaged_sites() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let other = found(w, A, 10);
        found(w, B, 20);
        w.claim_plot_for_city(home, plot(5));
        w.claim_plot_for_city(other, plot(12));
        let housing = |s: &GameState| [home, other].map(|id| economy::city_housing(r, s, id));
        let base = housing(w.state());
        finish(w, home, at(5));
        finish(
            w,
            other,
            District {
                kind: kind("neighborhood"),
                plot: plot(12),
            },
        );
        for (score, delta) in [
            (-4, [0, 2]),
            (-3, [0, 3]),
            (-1, [1, 4]),
            (0, [1, 4]),
            (2, [2, 5]),
            (3, [2, 5]),
            (4, [3, 6]),
        ] {
            for id in [home, other] {
                w.edit_city(id, |c| c.engineers.appeal = score);
            }
            assert_eq!(
                housing(w.state()),
                [base[0] + delta[0], base[1] + delta[1]],
                "appeal {score}"
            );
        }
        for x in [5, 12] {
            let id = w.state().board().district(plot(x)).unwrap();
            w.edit_district(id, |d| d.pillaged = true);
        }
        assert_eq!(housing(w.state()), base);
        assert_eq!(parks::appeal(r, w.state(), plot(5)), 3);
    });
}

#[test]
fn grove_and_sanctuary_stack_across_friendly_cities_without_improvements_or_specialists() {
    let r = stock_rules();
    let grove = building("grove");
    let sanctuary = building("sanctuary");
    assert_eq!((grove.index(), sanctuary.index()), (78, 79));
    assert_eq!(
        (r.building(grove).cost, r.building(sanctuary).cost),
        (150, 440)
    );
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 9);
        found(w, B, 18);
        w.claim_plot_for_city(city, plot(5));
        w.claim_plot_for_city(other, plot(7));
        w.edit_player_facts(A, |facts| facts.civics.insert(CivicKind::Mysticism.index()));
        let can = |w: &WorldMut<'_>, kind| {
            economy::can_produce(r, w.state(), city, Building(kind)).is_ok()
        };
        assert!(!can(w, grove));
        finish(w, city, at(5));
        assert!(can(w, grove));
        assert!(!can(w, sanctuary));
        w.edit_player_facts(A, |facts| {
            facts
                .civics
                .insert(r.building(sanctuary).prereq_civic.unwrap().index())
        });
        assert!(can(w, sanctuary));
        finish(w, city, Building(sanctuary));
        finish(w, city, Building(grove));
        let base = Terrain::Grassland.base_yields();
        assert_eq!(plot_output(w, 6), base);
        finish(w, other, at(7));
        assert_eq!(parks::appeal(r, w.state(), plot(6)), 2);
        assert_eq!(plot_output(w, 6), base + Yields::whole(1, 0, 1, 1, 0, 1));
        finish(w, other, Building(grove));
        assert_eq!(plot_output(w, 6), base + Yields::whole(2, 0, 1, 1, 0, 2));
        w.edit_city(city, |c| c.engineers.appeal = 2);
        let high = base + Yields::whole(4, 2, 2, 2, 4, 4);
        assert_eq!(plot_output(w, 6), high);
        w.pillage_building(other, grove);
        assert_eq!(plot_output(w, 6), base + Yields::whole(2, 2, 2, 2, 2, 2));
        w.add_city_building(other, grove);
        w.set_improvement(plot(6), ImprovementKind::Farm);
        assert_eq!(plot_output(w, 6).faith, 0);
        w.set_improvement_pillaged(plot(6), true);
        assert_eq!(plot_output(w, 6), base);
        w.set_improvement(plot(6), ImprovementKind::NONE);
        assert_eq!(plot_output(w, 6), high);
        economy::reassign_citizens(w, city);
        assert!(
            w.state()
                .cities()
                .get(city)
                .unwrap()
                .worked_plots
                .contains(&plot(6))
        );
        let jobs = economy::citizens::managed_plots(r, w.state(), A, city).unwrap();
        assert_eq!(
            jobs.iter().find(|j| j.plot == plot(6)).unwrap().yields,
            high
        );
        assert!(!jobs.iter().any(|j| j.plot == plot(5)));
        w.transfer_city(other, B);
        assert_eq!(plot_output(w, 6), base + Yields::whole(2, 2, 2, 2, 2, 2));
        city
    });
    let saved = bincode::serialize(sim.state()).unwrap();
    let state: GameState = bincode::deserialize(&saved).unwrap();
    assert_eq!(
        economy::city_yields(r, &state, city),
        economy::city_yields(r, sim.state(), city)
    );
}

#[test]
fn conservation_old_growth_and_reyna_affect_adjacent_park_tourism() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let park = parks::site(w.state(), plot(5)).unwrap();
        for p in park {
            w.claim_plot_for_city(city, p);
        }
        let p = park[0];
        w.set_feature(p, Feature::Woods);
        w.edit_city(city, |c| c.engineers.appeal = 2);
        w.create_park(c6_sim::state::works::Park {
            founder: A,
            city,
            plots: park,
        });
        let tourism = |s: &GameState| culture::player_tourism_per_turn(r, s, A);
        let base = tourism(w.state());
        let before = parks::appeal(r, w.state(), p);
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(
                r.building(building("sanctuary"))
                    .prereq_civic
                    .unwrap()
                    .index(),
            )
        });
        assert_eq!(parks::appeal(r, w.state(), p), before + 1);
        assert_eq!(tourism(w.state()), base + 1);
        let governor = GovernorKind::Reyna;
        w.edit_governors(A, |gov, posts| {
            posts[governor as usize] = city;
            gov.earned[governor as usize] = 1 | GovernorPromotion::ForestryManagement.bit();
            gov.sites
                .push((governor, city, governor.turns_to_establish()));
        });
        assert_eq!(plot_output(w, 5).gold, 200);
        assert_eq!(tourism(w.state()), base + 3);
        let neighbor = plot(4);
        w.set_feature(neighbor, Feature::Woods);
        let bonus = parks::appeal(r, w.state(), p);
        w.set_improvement(neighbor, ImprovementKind::LumberMill);
        assert_eq!(parks::appeal(r, w.state(), p), bonus - 1);
        assert_eq!(plot_output(w, 4).gold, 0);
    });
}
