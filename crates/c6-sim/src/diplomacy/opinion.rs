//! XP2 samples trade, incursions and net grievances on the owner's turn-start
//! signal. Changing a route or the signed balance between signals does not
//! retroactively change that snapshot.
use c6_core::{EntityId, PlayerId};
use c6_rules::modifier::opinion::Opinion::{self, *};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{OpinionScore, PromiseKind},
};

fn balance(s: &GameState, owner: PlayerId, other: PlayerId) -> i32 {
    let d = s.diplomacy();
    d.get(other, owner)
        .grievances
        .saturating_sub(d.get(owner, other).grievances)
}

fn third_party(s: &GameState, owner: PlayerId, other: PlayerId) -> i32 {
    let mut us = 0;
    let mut them = 0;
    for (id, p) in s.players().iter() {
        if p.alive && p.kind == PlayerKind::Major && id != owner && id != other {
            us += balance(s, id, owner);
            them += balance(s, id, other);
        }
    }
    them.max(0) - us.max(0)
}

pub(crate) fn start(w: &mut WorldMut<'_>, owner: PlayerId) {
    // XP2 deletes all three ordinary promise effects. Refusal and breach
    // contribute through grievances. Troop pledges are a separate system.
    for i in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(i);
        let s = w.state();
        let d = s.diplomacy();
        if owner == other
            || !d.has_met(owner, other)
            || !s
                .players()
                .get(other)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            continue;
        }
        let trading = super::alliances::has_route(s, owner, other)
            || super::alliances::has_route(s, other, owner);
        let samples = [
            (Trade, i32::from(trading) * Trade.def().amount),
            (
                Grievances,
                Grievances.def().for_grievances(balance(s, owner, other)),
            ),
            (
                ThirdPartyGrievances,
                ThirdPartyGrievances
                    .def()
                    .for_grievances(third_party(s, owner, other)),
            ),
            (
                SettledNearby,
                SettledNearby.def().amount * d.incursions(owner, other, PromiseKind::Settlement),
            ),
            (
                Archaeology,
                Archaeology.def().amount * d.incursions(owner, other, PromiseKind::Excavation),
            ),
        ];
        for (kind, value) in samples {
            w.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    value,
                    active: value != 0,
                    recovery_turns: 0,
                },
            );
        }
    }
}

pub(crate) fn incident(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion) {
    if owner == other
        || ![owner, other].into_iter().all(|id| {
            w.state()
                .players()
                .get(id)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        })
    {
        return;
    }
    if kind == RazedCity {
        // CityRazed returns AlwaysMet. A second raze never changes that
        // requirement, even if the original opinion has fully recovered.
        let mut history = w.state().diplomacy().get(other, owner).history;
        history.cities_razed += 1;
        w.set_diplomatic_history(other, owner, history);
        if history.cities_razed > 1 {
            return;
        }
    }
    let old = w.state().diplomacy().opinion(owner, other, kind);
    let value = match kind {
        LiberatedCity => kind.def().amount,
        Espionage | CultureBomb | RazedCity => kind.def().incident(old.value),
        _ => unreachable!(),
    };
    w.set_opinion(
        owner,
        other,
        kind,
        OpinionScore {
            value,
            active: kind == LiberatedCity,
            recovery_turns: 0,
        },
    );
}
