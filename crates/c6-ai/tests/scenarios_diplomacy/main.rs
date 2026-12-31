#[path = "../support/mod.rs"]
mod support;
use support::*;

#[path = "../support/drive.rs"]
mod offline;

fn votes(
    view: &PlayerView<'_>,
    issue: c6_sim::state::congress::Issue,
) -> impl Iterator<Item = c6_sim::state::congress::Vote> {
    use c6_sim::state::congress::{Resolution, Vote};
    let favor = view.player().diplomatic_favor;
    let speed = view.game_speed();
    let actor = view.actor();
    view.congress_targets(issue)
        .into_iter()
        .flat_map(move |target| {
            [true, false]
                .into_iter()
                .map(move |support| Resolution { target, support })
                .filter(move |choice| choice.allows_voter(actor))
                .flat_map(move |choice| {
                    (1..=u16::MAX)
                        .map(move |votes| Vote { choice, votes })
                        .take_while(move |v| v.cost(speed) <= favor)
                })
        })
}

mod alliances;
mod casus;
mod congress;
mod conquest;
mod deals;
mod diplomatic_speed;
mod duel_diplomacy;
mod duel_outcome;
mod duel_war;
mod envoys;
mod espionage;
mod exchanges;
mod missions;
mod pacts;
mod promises;
mod teams;
mod war_agreements;
mod world_eras;
