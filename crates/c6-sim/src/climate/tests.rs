use super::*;
use crate::state::climate::MapSize;
use crate::{MapProfile, MatchConfig, Simulator};
use c6_core::ResourceKind;
use c6_rules::stock_rules;

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);

#[test]
fn climate_stock_map_baseline_and_thresholds() {
    for (profile, size) in [
        (MapProfile::DuelPangaea, MapSize::Duel),
        (MapProfile::StandardContinents, MapSize::Standard),
    ] {
        let sim = Simulator::new_stock(MatchConfig {
            profile,
            ..Default::default()
        });
        let c = sim.state().climate();
        assert_eq!(c.map_size, Some(size));
        assert!(c.initial_removable.unwrap() > 0);
        assert_eq!(c.first_consumption, None);
        assert_eq!(c.level(sim.rules(), sim.state().game_speed()), 0);
    }
}

#[test]
fn climate_one_phase_per_round_even_with_overshoot_and_no_reversal_on_cooling() {
    let rules = stock_rules();
    let mut state = Simulator::new_stock(MatchConfig::default()).snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut events = Vec::new();
    // 763 coal -> 2502, less 20% from light clearing -> 2001.
    consume(&mut w, A, ResourceKind::Coal, 763, Usage::Power);
    w.runtime_mut().take_events();
    for n in 1..=7u8 {
        w.set_turn(u32::from(n) + 1);
        advance(&mut w);
        events.extend(w.runtime_mut().take_events());
        let c = w.state().climate();
        assert_eq!(c.total_co2(rules, w.state().game_speed()), 2001);
        assert_eq!(c.level(rules, w.state().game_speed()), 8);
        assert_eq!(c.phase, n);
        assert_eq!(c.halts_fertility(), n >= 4);
        assert_eq!(c.fertility_removal_chance(), n.saturating_sub(4) * 15);
        assert_eq!(
            events.pop(),
            Some(GameEvent::ClimatePhaseChanged { phase: n })
        );
        if n == 1 {
            assert_eq!(c.average_change, 1251);
            assert_eq!(c.favor_change(A), -20);
            assert_eq!(c.favor_change(B), 0);
        }
    }
    recapture(&mut w, A, 2_600_000, 0);
    w.set_turn(9);
    advance(&mut w);
    events.extend(w.runtime_mut().take_events());
    assert!(events.is_empty());
    let c = w.state().climate();
    assert_eq!(c.phase, 7);
    assert!(c.temperature_change(rules, w.state().game_speed()) < 0.);
    assert_eq!(c.worst_change, 0);
}

#[test]
fn climate_sums_rounded_major_footprints_and_keeps_eliminated_emissions() {
    let r = stock_rules();
    let mut state = Simulator::new_stock(MatchConfig::default()).snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    consume(
        &mut w,
        PlayerId::new(2),
        ResourceKind::Coal,
        100,
        Usage::Power,
    );
    consume(&mut w, A, ResourceKind::Iron, 100, Usage::Unit);
    assert!(w.state().climate().accounts.is_empty());
    consume(&mut w, A, ResourceKind::Uranium, 1, Usage::Project);
    consume(&mut w, A, ResourceKind::Oil, 1, Usage::Power);
    consume(&mut w, B, ResourceKind::Oil, 1, Usage::Power);
    w.player_mut(B).unwrap().set_alive(false);
    w.set_turn(2);
    advance(&mut w);
    let c = w.state().climate();
    assert_eq!(c.project_emissions, 768);
    assert_eq!(
        c.account(A).unwrap().co2(r, w.state().game_speed(), false),
        2
    );
    assert_eq!(c.average_change, 2);
    assert_eq!(
        c.account(B).unwrap().co2(r, w.state().game_speed(), false),
        1
    );
    assert_eq!(c.total_co2(r, w.state().game_speed()), 2);
}

#[test]
fn climate_deforestation_uses_strict_bounds_and_running_average() {
    let mut c = Climate {
        initial_removable: Some(100),
        ..Default::default()
    };
    for (i, (removed, points, modifier)) in [(10, 1, 10), (25, 4, 30), (40, 9, 50), (100, 9, 30)]
        .into_iter()
        .enumerate()
    {
        c.removed_features = removed;
        deforestation(&mut c, i as u32 + 1, true);
        assert_eq!(c.deforestation_points, points);
        assert_eq!(c.modifier_percent, modifier);
    }
    deforestation(&mut c, 5, false);
    assert_eq!(c.deforestation_points, 8);
    assert_eq!(c.modifier_percent, 10);
}

#[test]
fn climate_speed_normalizes_each_payment_but_accumulates_full_fuel_before_player_rounding() {
    use c6_rules::GameSpeed::*;
    let r = stock_rules();
    for (speed, unit, display) in [
        (Online, 1960, 656),
        (Quick, 1462, 489),
        (Standard, 980, 328),
        (Epic, 653, 218),
        (Marathon, 326, 109),
    ] {
        let mut state = Simulator::new_stock_at_speed(MatchConfig::default(), speed).snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        consume(&mut w, A, ResourceKind::Coal, 100, Usage::Power);
        consume(&mut w, A, ResourceKind::Oil, 1, Usage::Unit);
        consume(&mut w, A, ResourceKind::Coal, 0, Usage::Power);
        consume(&mut w, A, ResourceKind::Coal, -1, Usage::Power);
        let mut events = Vec::new();
        events.extend(w.runtime_mut().take_events());
        assert_eq!(
            events,
            [(ResourceKind::Coal, 100), (ResourceKind::Oil, 1)].map(|(resource, amount)| {
                GameEvent::ResourceConsumed {
                    player: A,
                    resource,
                    amount,
                }
            })
        );
        let c = w.state().climate();
        let account = c.account(A).unwrap();
        assert_eq!(c.unit_emissions, unit);
        assert_eq!(account.fuels[1].total.weighted_q8, 128);
        assert_eq!(account.fuels[1].co2(r, speed, false), 0);
        assert_eq!(account.fuels[0].co2(r, speed, true), display);
        assert_eq!(account.co2(r, speed, false), display);
        assert_eq!(c.total_co2(r, speed), display);
        w.set_turn(2);
        warming(&mut w);
        let c = w.state().climate();
        assert_eq!(c.account(A).unwrap().current, display);
        assert_eq!(c.total_co2(r, speed), display * 80 / 100);
        assert_eq!(
            c.temperature_change(r, speed),
            (display * 80 / 100) as f32 / 500.
        );
    }
}

#[test]
fn quick_climate_divides_before_scaling_and_subtracts_unscaled_capture() {
    let r = stock_rules();
    let speed = GameSpeed::Quick;
    let mut s = Simulator::new_stock_at_speed(MatchConfig::default(), speed).snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    consume(&mut w, A, ResourceKind::Coal, 1, Usage::Power);
    consume(&mut w, A, ResourceKind::Oil, 1, Usage::Route);
    let account = w.state().climate().account(A).unwrap();
    assert_eq!(account.fuels[0].co2(r, speed, true), 4);
    assert_eq!(account.fuels[1].co2(r, speed, true), 2);
    assert_eq!(account.co2(r, speed, true), 7);
    recapture(&mut w, A, 801, 0);
    // 5240 / 67 * 100 - 801 = 6999.
    assert_eq!(w.state().climate().total_co2(r, speed), 6);
    reset_consumption(&mut w, A);
    let account = w.state().climate().account(A).unwrap();
    assert_eq!(account.co2(r, speed, true), 0);
    assert_eq!(account.co2(r, speed, false), 6);
}

#[test]
fn climate_later_opening_waits_one_round_even_when_a_sea_event_is_due() {
    let mut state = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        crate::StockSetup {
            start_era: c6_rules::Era::Industrial,
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let start = w.state().start_turn();
    assert_eq!(w.state().turn(), start);
    assert!(start > 2);
    consume(&mut w, A, ResourceKind::Coal, 763, Usage::Power);
    w.runtime_mut().take_events();
    let rng = *w.gameplay_rng();
    let mut events = Vec::new();
    advance(&mut w);
    events.extend(w.runtime_mut().take_events());
    assert_eq!(*w.gameplay_rng(), rng);
    assert!(events.is_empty());
    assert_eq!(w.state().climate().phase, 0);
    w.set_turn(start + 1);
    advance(&mut w);
    events.extend(w.runtime_mut().take_events());
    assert_ne!(*w.gameplay_rng(), rng);
    assert_eq!(events, [GameEvent::ClimatePhaseChanged { phase: 1 }]);
}
