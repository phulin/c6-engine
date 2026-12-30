//! Opening Duel city production. Keep amounts in 1/6400 production.
use c6_sim::state::ProductionItem;
use c6_sim::{Observation, Simulator};
use serde_json::json;

fn name(sim: &Simulator, item: ProductionItem) -> String {
    let (prefix, key) = match item {
        ProductionItem::Building(k) => ("BUILDING", &sim.rules().building(k).key),
        ProductionItem::Unit(k) => ("UNIT", &sim.rules().unit(k).key),
        _ => panic!("unsupported opening order {item:?}"),
    };
    format!("{prefix}_{}", key.to_ascii_uppercase())
}

fn precise(value: i32, fraction: u8) -> i64 {
    i64::from(value) * 64 + i64::from(fraction)
}

pub(super) fn credits(sim: &Simulator, events: &[Observation]) {
    if std::env::var_os("C6_AUDIT_BUILDS").is_none() {
        return;
    }
    for event in events {
        if let c6_sim::Observation::ProductionCredited {
            city,
            item,
            added,
            progress,
            cost_hundredths,
        } = *event
        {
            let s = sim.state();
            let c = s.cities().get(city).unwrap();
            let done = events.contains(&c6_sim::Observation::ProductionCompleted { city, item });
            println!(
                "C6_CREDIT {}",
                json!([
                    s.turn(),
                    c.owner,
                    added,
                    name(sim, item),
                    progress,
                    cost_hundredths,
                    precise(c.production_overflow, c.overflow_fraction),
                    done
                ])
            );
        }
    }
}

pub(super) fn round(sim: &Simulator) {
    let s = sim.state();
    if s.turn() == 1 || std::env::var_os("C6_AUDIT_BUILDS").is_none() {
        return;
    }
    let mut cities = vec![];
    for (_, c) in s.cities().iter() {
        let orders = c
            .queue
            .iter()
            .map(|o| name(sim, o.item))
            .collect::<Vec<_>>();
        let mut progress = serde_json::Map::new();
        for order in c
            .queue
            .iter()
            .chain(&c.suspended)
            .filter(|o| o.has_progress())
        {
            let key = name(sim, order.item);
            assert!(
                progress
                    .insert(key, precise(order.progress, order.fraction).into())
                    .is_none()
            );
        }
        let buildings = sim
            .rules()
            .buildings
            .iter()
            .enumerate()
            .filter(|(i, _)| c.buildings.contains(*i))
            .map(|(_, b)| format!("BUILDING_{}", b.key.to_ascii_uppercase()))
            .collect::<Vec<_>>();
        cities.push(json!({"owner":c.owner,"queue":orders,"progress":progress,
            "overflow":precise(c.production_overflow,c.overflow_fraction),"buildings":buildings}));
    }
    println!("C6_BUILDS {}", json!([s.turn() - 1, cities]));
}
