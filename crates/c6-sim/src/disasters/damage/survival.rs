use super::*;
use crate::state::{StandingOrder, game::Waypoint};
use crate::{Simulator, world::spawn_unit};
use c6_core::UnitKind;
use c6_rules::{Leader, UnitClass, disasters::EVENTS, stock_rules};

const ROME: PlayerId = PlayerId::new(0);
const CHINA: PlayerId = PlayerId::new(1);
const BANK: PlotId = PlotId::new(429);

fn opening() -> GameState {
    Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot()
}

#[test]
fn eruption_skips_retreating_civilians_and_secondary_layers() {
    let r = stock_rules();
    let mut state = opening();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let band = r
        .units
        .iter()
        .find(|u| u.promotion_class == UnitClass::RockBand)
        .unwrap()
        .kind;
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, BANK, None);
    let protected = [
        UnitKind::Naturalist,
        band,
        r.archaeology.unwrap().archaeologist,
        UnitKind::Trader,
        UnitKind::Missionary,
    ]
    .map(|k| spawn_unit(&mut w, CHINA, k, BANK, None));
    let event = EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano && e.severity == Severity::Extreme)
        .unwrap();
    // Sixth chance draw on a single plot is the civilian row.
    let seed = (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&rng| {
            let mut rolls = rng;
            for _ in 0..5 {
                rolls.below(100);
            }
            rolls.below(100) < event.casualties
        })
        .unwrap();
    *w.gameplay_rng() = seed;
    let mut record = Occurrence::new(
        w.state().turn(),
        event.source,
        event.severity,
        PlotId::new(428),
    );
    let mut impact = Impact::default();
    resolve(&mut w, event, &[BANK], &mut record, &mut impact);
    assert!(w.state().units().get(builder).is_none());
    for id in protected {
        assert_eq!(w.state().units().get(id).unwrap().hp, 100);
    }
    assert_eq!(
        impact.0,
        [(
            ROME,
            Losses {
                units: 1,
                ..Default::default()
            }
        )]
    );
    impact.report(&mut w, &mut record);
    assert_eq!(record.units_lost, 1);
    let mut rolls = seed;
    for _ in 0..9 {
        rolls.below(100);
    }
    assert_eq!(w.state().rng().gameplay, rolls);
}

#[test]
fn river_clears_shared_path_without_cancelling_the_surviving_builders_destination() {
    let mut state = opening();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let soldier = spawn_unit(&mut w, ROME, UnitKind::Warrior, BANK, None);
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, BANK, None);
    w.link_escort(soldier, builder);
    let destination = PlotId::new(385);
    let order = StandingOrder::MoveTo {
        destination,
        allow_attack: false,
    };
    for id in [soldier, builder] {
        w.edit_unit(id, |u| u.standing_order = order);
        w.set_waypoints(
            id,
            vec![Waypoint {
                plot: destination,
                turn: 1,
                tunnel: false,
                unseen: false,
            }],
        );
    }
    let mut impact = Impact::default();
    units(&mut w, BANK, Land, 30, Source::River, &mut impact);
    let u = w.state().units().get(soldier).unwrap();
    assert_eq!(u.standing_order, StandingOrder::None);
    assert!((51..=70).contains(&u.hp));
    assert!(u.escort.is_some());
    assert_eq!(
        w.state().units().get(builder).unwrap().standing_order,
        order
    );
    for id in [builder, soldier] {
        assert!(w.take_waypoints(id).is_empty());
    }
}

#[test]
fn settlement_loss_filters_only_the_eliminated_players_rows_at_signal_time() {
    let mut state = opening();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let settler = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == ROME && u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    w.move_unit(settler, BANK);
    let mut record = Occurrence::new(w.state().turn(), Source::River, Severity::Major, BANK);
    let mut impact = Impact::default();
    for (owner, plot) in [(ROME, PlotId::new(385)), (CHINA, PlotId::new(430))] {
        spawn_unit(&mut w, owner, UnitKind::Builder, plot, None);
        apply(&mut w, plot, Civilians, 30, &mut record, &mut impact);
    }
    apply(&mut w, BANK, Civilians, 30, &mut record, &mut impact);
    assert!(!w.state().players().get(ROME).unwrap().alive);
    impact.report(&mut w, &mut record);
    assert_eq!(record.units_lost, 1);
}

#[test]
fn hurricane_rolls_embarked_infantry_as_land_then_naval_damage_for_its_escort() {
    let mut state = opening();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let sea = (0..w.state().board().plot_count())
        .map(|n| PlotId::new(n as u32))
        .find(|&p| w.state().board().is_navigable_water(p))
        .unwrap();
    let ship = spawn_unit(&mut w, ROME, UnitKind::Galley, sea, None);
    let soldier = spawn_unit(&mut w, ROME, UnitKind::Warrior, sea, None);
    w.link_escort(ship, soldier);
    w.edit_unit(soldier, |u| u.embarked = true);
    w.edit_unit(ship, |u| u.hp = 60);
    let event = c6_rules::weather::STORMS
        .into_iter()
        .find(|e| e.source == Source::Hurricane && e.severity == Severity::Extreme)
        .unwrap();
    let mut record = Occurrence::new(w.state().turn(), event.source, event.severity, sea);
    let mut rolls = w.state().rng().gameplay;
    for _ in 0..7 {
        rolls.below(100);
    }
    let hp = 60 - rolls.below(20) as i16;
    rolls.below(100);
    rolls.below(20);
    let mut impact = Impact::default();
    weather(&mut w, sea, event, 100, &mut record, &mut impact);
    impact.report(&mut w, &mut record);
    assert_eq!(w.state().rng().gameplay, rolls);
    assert_eq!(record.units_lost, 1);
    assert!(w.state().units().get(ship).is_none());
    let survivor = w.state().units().get(soldier).unwrap();
    assert_eq!(survivor.hp, hp);
    assert!(survivor.embarked && survivor.escort.is_none());
}
