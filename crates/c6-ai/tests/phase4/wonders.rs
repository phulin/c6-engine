use super::*;
use c6_rules::{Channel, TargetKind};
use c6_sim::modifiers::{EvalContext, sum_i32};
use c6_state::ProductionItem;

fn build(w: &mut WorldMut<'_>, city: CityId, key: &str, x: u32) {
    let rules = stock_rules().0;
    let kind = rules.wonders.iter().find(|d| d.key == key).unwrap().kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        rules,
        w,
        &rt,
        city,
        ProductionItem::Wonder {
            kind,
            plot: plot(x),
        },
    );
}

#[test]
fn pyramids_grant_one_builder_and_transfer_only_the_recurring_bonus() {
    let (rules, ids) = stock_rules();
    let bonus = |s: &GameState, p| {
        sum_i32(
            rules,
            s,
            TargetKind::Player,
            Channel::BuilderCharges,
            &EvalContext::for_player(p),
        )
    };
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 15);
        build(w, city, "pyramids", 3);
        city
    });
    let mut state = sim.snapshot();
    assert_eq!(bonus(&state, A), 1);
    assert_eq!(bonus(&state, B), 0);
    let unit = state
        .units()
        .iter()
        .find(|(_, u)| u.kind == ids.builder)
        .unwrap()
        .1;
    assert_eq!(unit.charges, rules.unit(ids.builder).charges + 1);
    state.world_mut(&mut DeltaLog::new()).transfer_city(city, B);
    assert_eq!(bonus(&state, A), 0);
    assert_eq!(bonus(&state, B), 1);
    assert_eq!(
        state
            .units()
            .iter()
            .filter(|(_, u)| u.kind == ids.builder)
            .count(),
        1
    );
}

#[test]
fn petra_bonuses_stay_within_host_territory_and_exclude_floodplains() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, A, 9);
        found(w, B, 15);
        for x in [2, 3, 4, 10] {
            w.set_terrain(plot(x), Terrain::Desert, false);
        }
        w.set_feature(plot(4), c6_rules::Feature::Floodplains);
        build(w, city, "petra", 2);
    });
    let y = |x| economy::plot_yields(sim.rules(), sim.state(), plot(x), Some(A));
    assert_eq!(y(3) - y(10), c6_core::Yields::whole(2, 1, 2, 0, 0, 0));
    assert_eq!(y(4).gold, y(10).gold);
}

#[test]
fn free_research_preserves_overflow_and_credits_granted_civic_progress() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 15);
        let mut p = w.player_mut(A).unwrap();
        p.set_science_overflow(200);
        p.set_culture_overflow(300);
        p.set_lifetime_culture(123);
        build(w, city, "oxford_university", 2);
        build(w, city, "bolshoi_theatre", 4);
    });
    let p = sim.state().players().get(A).unwrap();
    assert_eq!((p.techs.count(), p.civics.count()), (2, 2));
    assert_eq!(
        (p.science_overflow, p.culture_overflow, p.lifetime_culture),
        (
            200,
            300,
            123 + p.civic_progress.iter().map(|&v| i64::from(v)).sum::<i64>()
        )
    );
}
#[test]
fn jebel_barkal_desert_hills_grant_six_iron_once_per_turn_and_faith_to_owned_centers_within_six() {
    let (r, i) = stock_rules();
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "jebel_barkal")
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let near = found(w, A, 9);
        let far = found(w, A, 14);
        let enemy = found(w, B, 6);
        let item = ProductionItem::Wonder {
            kind,
            plot: plot(3),
        };
        w.set_terrain(plot(3), Terrain::Desert, true);
        assert!(economy::can_produce(r, w.state(), city, item).is_err());
        w.player_mut(A).unwrap().insert_tech(i.iron_working);
        for (t, hills, legal) in [
            (Terrain::Grassland, true, false),
            (Terrain::Desert, false, false),
            (Terrain::Desert, true, true),
        ] {
            w.set_terrain(plot(3), t, hills);
            assert_eq!(
                economy::can_produce(r, w.state(), city, item).is_ok(),
                legal
            );
        }
        economy::complete_item(r, w, &SimRuntime::rebuild(w.state()), city, item);
        for (owner, c, faith) in [(A, city, 400), (A, near, 400), (A, far, 0), (B, enemy, 0)] {
            assert_eq!(
                c6_sim::modifiers::sum_yields(
                    r,
                    w.state(),
                    TargetKind::City,
                    Channel::YieldFlat,
                    &EvalContext::for_city(owner, c)
                )
                .faith,
                faith
            );
        }
        for stock in [6, 12] {
            economy::collect_strategic_resources(r, w, A);
            economy::collect_strategic_resources(r, w, B);
            assert_eq!(
                w.state().players().get(A).unwrap().strategic_stock[i.iron.index()],
                stock
            );
            assert_eq!(
                w.state().players().get(B).unwrap().strategic_stock[i.iron.index()],
                0
            );
        }
    });
}

fn huey() -> c6_core::WonderKind {
    stock_rules()
        .0
        .wonders
        .iter()
        .find(|d| d.key == "huey_teocalli")
        .unwrap()
        .kind
}

#[test]
fn huey_requires_a_lake_shore_and_counts_the_wonder_plot_and_foreign_lakes_once() {
    use c6_core::EntityId;
    use c6_rules::Feature;
    let (r, _) = stock_rules();
    let kind = huey();
    let item = ProductionItem::Wonder {
        kind,
        plot: plot(4),
    };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let foreign = found(w, B, 9);
        w.claim_plot_for_city(city, plot(4));
        w.claim_plot_for_city(foreign, plot(5));
        w.player_mut(A)
            .unwrap()
            .insert_tech(r.wonder(kind).prereq_tech.unwrap());
        let valid = |w: &WorldMut<'_>| economy::can_produce(r, w.state(), city, item).is_ok();
        assert!(!valid(w));
        w.set_terrain(plot(4), Terrain::Coast, false);
        assert!(!valid(w));
        w.set_feature(plot(4), Feature::Lake);
        assert!(valid(w));
        for p in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(4))
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            w.set_terrain(p, Terrain::Coast, false);
            w.set_feature(p, Feature::Lake);
        }
        assert!(!valid(w));
        w.set_feature(plot(3), Feature::None);
        w.set_terrain(plot(3), Terrain::Grassland, false);
        assert!(valid(w));
        city
    });
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let mut s = sim.snapshot();
    let amenities = |s: &GameState| economy::city_net_amenities(r, s, city);
    let old = amenities(&s);
    assert_eq!(
        economy::credit_production(
            r,
            &mut s.world_mut(&mut DeltaLog::new()),
            sim.runtime(),
            city,
            100000
        ),
        Some(item)
    );
    assert_eq!(amenities(&s), old + 6);
    assert_eq!(s.cities().get(city).unwrap().wonder_amenities, 6);
    s.world_mut(&mut DeltaLog::new())
        .set_feature(plot(5), Feature::None);
    let restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(amenities(&restored), old + 6);
}

#[test]
fn huey_yields_apply_empire_wide_and_move_on_capture_while_the_city_keeps_amenities() {
    let (r, i) = stock_rules();
    let (mut sim, (city, u)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        let city = found(w, B, 8);
        for x in [1, 9, 16] {
            w.set_terrain(plot(x), Terrain::Coast, false);
            w.set_feature(plot(x), c6_rules::Feature::Lake);
        }
        w.set_terrain(plot(3), Terrain::Coast, false);
        build(w, city, "huey_teocalli", 9);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, i.warrior, 7))
    });
    let yields = |s: &GameState, x, owner| economy::plot_yields(r, s, plot(x), Some(owner));
    let first = yields(sim.state(), 1, A);
    let second = yields(sim.state(), 16, B);
    let sea = yields(sim.state(), 3, A);
    attack(&mut sim, u, 8);
    let bonus = c6_core::Yields::whole(1, 1, 0, 0, 0, 0);
    assert_eq!(yields(sim.state(), 1, A), first + bonus);
    assert_eq!(yields(sim.state(), 16, B), second - bonus);
    assert_eq!(yields(sim.state(), 3, A), sea);
    assert_eq!(sim.state().cities().get(city).unwrap().wonder_amenities, 1);
}

fn local_percent(s: &GameState, city: CityId) -> c6_core::Yields {
    c6_sim::modifiers::sum_yields(
        stock_rules().0,
        s,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &EvalContext::for_city(A, city),
    )
}

#[test]
fn amundsen_scott_counts_owned_snow_in_three_rings_for_each_city_including_hills_and_center() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let host = found(w, A, 2);
        let inland = found(w, A, 10);
        let other = found(w, A, 15);
        found(w, B, 21);
        build(w, host, "amundsen_scott_research_station", 3);
        let bonuses = |s: &GameState, id| {
            let y = local_percent(s, id);
            (y.production, y.science)
        };
        assert_eq!(bonuses(w.state(), host), (10, 20));
        for x in [9, 10, 11, 13, 14] {
            w.set_terrain(plot(x), Terrain::Snow, x == 11);
        }
        assert_eq!(bonuses(w.state(), inland), (10, 20));
        // XP2's count starts at one. The fourth owned snow tile, on ring
        // three and assigned to the neighboring city, meets the threshold.
        w.claim_plot_for_city(other, plot(13));
        assert_eq!(bonuses(w.state(), inland), (20, 40));
        assert_eq!(bonuses(w.state(), other), (10, 20));
        w.set_terrain(plot(10), Terrain::Tundra, false);
        assert_eq!(bonuses(w.state(), inland), (10, 20));
    });
}

#[test]
fn casa_requires_established_governors_and_uses_the_home_continent() {
    use c6_rules::GovernorKind as G;
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_continent(plot(2), 1);
        w.set_continent(plot(9), 2);
        let capital = found(w, A, 2);
        let away = found(w, A, 9);
        found(w, B, 17);
        build(w, capital, "casa_de_contratacion", 3);
        assert_eq!(w.state().players().get(A).unwrap().governor_titles, 3);
        let bonuses = |s: &GameState, id| {
            let y = local_percent(s, id);
            (y.production, y.gold, y.faith)
        };
        w.assign_governor(A, G::Victor, away);
        w.assign_governor(A, G::Magnus, capital);
        assert_eq!(bonuses(w.state(), away), (0, 0, 0));
        for _ in 0..5 {
            w.advance_governors(A);
        }
        assert_eq!(bonuses(w.state(), away), (15, 15, 15));
        assert_eq!(bonuses(w.state(), capital), (0, 0, 0));
        w.unassign_governor(A, away);
        assert_eq!(bonuses(w.state(), away), (0, 0, 0));
    });
}
