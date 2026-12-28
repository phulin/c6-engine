//! Isolate queue accounting in the stock Duel. Online prices and production
//! come from CIVVIS. No Online map, leader bonuses or AI decisions are modeled.
use super::*;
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
        let (_, ids) = stock_rules();
        match self {
            Self::UnitSettler => ProductionItem::Unit(ids.settler),
            Self::UnitSlinger => ProductionItem::Unit(ids.slinger),
            Self::UnitWarrior => ProductionItem::Unit(ids.warrior),
            Self::BuildingMonument => ProductionItem::Building(ids.monument),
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
    let rules = stock_rules().0;
    let mut s = duel();
    // China has no free Monument.
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let seed = &steps[0];
    assert_eq!(seed.action, Action::Seed);
    w.edit_city(city, |c| c.population = seed.pop);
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
            economy::queue::place_order(rules, &mut w, city, order, false);
        }
        if matches!(step.action, Action::Yield | Action::SwitchYield) {
            let rt = SimRuntime::rebuild(w.state());
            assert_eq!(
                economy::credit_production(rules, &mut w, &rt, city, step.production * 100),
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
