//! Civilization and leader modifiers and event grants.
use crate::{Grant::*, Leader, LeaderDef, StockIds};

pub(crate) fn populate(def: &mut LeaderDef, ids: StockIds) {
    def.events = match def.leader {
        Leader::Trajan => vec![FoundBuilding(ids.monument)],
        Leader::Kupe => vec![
            StartTech(ids.sailing),
            StartTech(ids.shipbuilding),
            CapitalPopulation(1),
            CapitalBuilder,
        ],
        Leader::Dido => vec![StartBoost(ids.writing)],
        Leader::Gorgo => vec![KillCulturePercent(50)],
        Leader::Tomyris => vec![HealOnKill(30)],
        _ => vec![],
    };
}
