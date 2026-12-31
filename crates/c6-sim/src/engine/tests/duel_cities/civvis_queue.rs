//! Isolate queue accounting in the stock Duel. Online prices and production
//! come from CIVVIS. No Online map, leader bonuses or AI decisions are modeled.
use super::*;
use c6_core::UnitKind;
use serde::Deserialize;

#[derive(Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Build {
    UnitSettler,
    UnitSlinger,
    UnitWarrior,
    BuildingMonument,
}

impl Build {
    fn item(self) -> ProductionItem {
        match self {
            Self::UnitSettler => ProductionItem::Unit(UnitKind::Settler),
            Self::UnitSlinger => ProductionItem::Unit(UnitKind::Slinger),
            Self::UnitWarrior => ProductionItem::Unit(UnitKind::Warrior),
            Self::BuildingMonument => ProductionItem::Building(c6_core::BuildingKind::Monument),
        }
    }
}

#[derive(Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Action {
    Seed,
    Switch,
    SwitchYield,
    Yield,
    Interrupt,
    Resume,
}

#[derive(Deserialize, Debug)]
struct Frame {
    run: String,
    turn: u32,
    frame: u32,
    action: Action,
    producing: Build,
    production_progress: i32,
    production_cost: i32,
    production: i32,
    pop: u16,
}

fn replay(steps: &[Frame]) {
    let mut s = duel();
    // China has no free Monument.
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let seed = &steps[0];
    assert_eq!(seed.action, Action::Seed);
    w.set_city_population(city, seed.pop);
    let mut paid = seed.production_progress * 100;
    for step in steps {
        let key = format!(
            "{} {}/{} {:?}",
            step.run, step.turn, step.frame, step.producing
        );
        let item = step.producing.item();
        if step.action != Action::Yield {
            let order = ProductionOrder {
                item,
                cost: step.production_cost * 100,
                progress: if step.action == Action::Seed { paid } else { 0 },
                fraction: 0,
            };
            economy::queue::place_request(
                &mut w,
                city,
                order,
                crate::state::QueuePlacement::Replace(0),
                None,
            );
        }
        if matches!(step.action, Action::Yield | Action::SwitchYield) {
            assert_eq!(
                economy::credit_production(&mut w, city, step.production * 100),
                None,
                "{key}"
            );
        }
        let c = w.state().cities().get(city).unwrap();
        let active = c.active_order().expect("admitted opening order");
        assert_eq!(active.item, item, "{key} producing");
        assert_eq!(c.production_overflow, 0, "{key} unassigned overflow");
        if item != seed.producing.item() {
            let retained = c.suspended.iter().find(|o| o.item == seed.producing.item());
            assert_eq!(retained.map(|o| o.progress), Some(paid), "{key} suspended");
        } else {
            paid = active.progress;
        }
        if !matches!(step.action, Action::Seed | Action::Interrupt) {
            println!(
                "{key} production_progress native={} engine={}",
                step.production_progress,
                active.progress / 100
            );
            assert_eq!(
                active.progress,
                step.production_progress * 100,
                "{key} production_progress (hundredths)"
            );
        }
    }
}

#[test]
#[ignore = "run scripts/native/civvis_queue.py with a CIVVIS checkout"]
fn recorded() {
    let cases: Vec<Vec<Frame>> =
        serde_json::from_str(&std::env::var("CIVVIS_QUEUE").unwrap()).unwrap();
    assert!(!cases.is_empty());
    for steps in cases {
        replay(&steps);
    }
}
