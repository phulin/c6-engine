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
