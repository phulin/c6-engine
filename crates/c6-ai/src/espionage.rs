//! Select assignments through the same private projection as human players.
use c6_sim::state::espionage::Mission::*;
use c6_sim::{Command, espionage::Order};
use c6_view::PlayerView;

pub fn choose(view: &PlayerView<'_>) -> Option<Command> {
    for (i, agent) in view.player().espionage.spies.iter().enumerate() {
        let Some(agent) = agent.filter(|a| a.captured_by.is_none()) else {
            continue;
        };
        let spy = i as u16;
        if agent.station.is_some_and(|s| s.assignment.is_some()) {
            continue;
        }
        // A recruit now starts in the training city. Keep the driver's
        // existing preference for sending one spy to each visible target.
        if agent.station.is_none_or(|s| s.owner == view.actor())
            && let Some(order) = view
                .iter_visible_foreign_cities()
                .filter(|c| {
                    !view
                        .player()
                        .espionage
                        .spies
                        .iter()
                        .flatten()
                        .any(|a| a.station.is_some_and(|s| s.city == c.id))
                })
                .map(|c| Order::Dispatch { spy, city: c.id })
                .find(|&order| view.can_order_spy(order))
        {
            return Some(Command::Espionage(order));
        }
        if let Some(s) = agent.station {
            let missions: &[_] = if s.owner == view.actor() {
                &[Counterspy]
            } else if view.player().espionage.sources_until(s.owner, s.city) <= view.turn() {
                &[GainSources]
            } else {
                &[
                    DisruptRocketry,
                    SabotageProduction,
                    SiphonFunds,
                    StealTechBoost,
                    FomentUnrest,
                ]
            };
            if let Some(order) = missions
                .iter()
                .map(|&mission| Order::Operate { spy, mission })
                .find(|&order| view.can_order_spy(order))
            {
                return Some(Command::Espionage(order));
            }
        } else if let Some(order) = view
            .owned_cities()
            .map(|(id, _)| id)
            .map(|city| Order::Dispatch { spy, city })
            .find(|&order| view.can_order_spy(order))
        {
            return Some(Command::Espionage(order));
        }
    }
    None
}
