//! XP2 samples trade, incursions, grievances and third parties on the owner's turn-start
//! signal. Changing a route or the signed balance between signals does not
//! retroactively change that snapshot.
use crate::WorldMut;
use crate::state::{
    GameState, PlayerKind,
    diplomacy::{OpinionScore, PromiseKind},
};
use c6_core::{EntityId, PlayerId};
use c6_rules::modifier::opinion::Opinion::{self, *};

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

// DiplomacyThirdPartyEffects rounds each incident away from zero
// after Q8 division. Only the total for each effect is capped.
fn connections(s: &GameState, owner: PlayerId, other: PlayerId) -> [(Opinion, i32); 8] {
    let d = s.diplomacy();
    let mut scores = [
        (SurpriseWarOnFriend, 0),
        (DenouncedFriend, 0),
        (FriendOfFriend, 0),
        (AlliedWithFriend, 0),
        (SurpriseWarOnEnemy, 0),
        (DenouncedEnemy, 0),
        (FriendOfEnemy, 0),
        (AlliedWithEnemy, 0),
    ];
    for (id, p) in s.players().iter() {
        if id == owner || id == other || !p.alive || p.kind != PlayerKind::Major {
            continue;
        }
        let ours = d.get(owner, id);
        let friend = ours.friendship || ours.alliance;
        let enemy = ours.at_war || ours.history.denounced_on.is_some();
        if !friend && !enemy {
            continue;
        }
        let theirs = d.get(other, id);
        let dates = if theirs.friendship || theirs.alliance {
            d.requirements(other, id)
        } else {
            Default::default()
        };
        let incidents = [
            (theirs.initiated_war == Some(crate::state::diplomacy::WarCause::Surprise))
                .then_some(theirs.war_changed_turn),
            theirs.history.denounced_on,
            dates.friendship_on.filter(|_| theirs.friendship),
            dates.alliance_on.filter(|_| theirs.alliance),
        ];
        for (group, applies) in scores.chunks_exact_mut(4).zip([friend, enemy]) {
            if !applies {
                continue;
            }
            for ((kind, total), date) in group.iter_mut().zip(incidents) {
                let Some(turn) = date else { continue };
                let remaining = 30_u32.saturating_sub(s.turn().saturating_sub(turn));
                let amount = kind.def().amount;
                let magnitude = (remaining * 256 / 30 * amount.unsigned_abs()).div_ceil(256);
                *total += amount.signum() * magnitude as i32;
            }
        }
    }
    scores.map(|(kind, total)| (kind, total.clamp(-8, 8)))
}

pub(crate) fn start(w: &mut WorldMut<'_>, owner: PlayerId) {
    super::agendas::peacekeeper_turn(w, owner);
    let leader = w.state().players().get(owner).and_then(|p| p.leader);
    let geography = leader.and_then(c6_rules::Leader::geography_opinions);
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
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            continue;
        }
        super::agendas::activate(w, owner, other);
        if let Some(kinds) = geography {
            super::neighbors::activate(w, owner, other, kinds);
        }
        w.sample_treaty_opinions(other, owner);
        let s = w.state();
        let d = s.diplomacy();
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
        for (kind, value) in samples.into_iter().chain(connections(s, owner, other)) {
            w.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    value,
                    active: value != 0,
                    turns_since_change: 0,
                },
            );
        }
    }
}

pub(crate) fn incident(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kind: Opinion) {
    if owner == other {
        return;
    }
    // Disposition counters belong to the actor and the actual recipient
    // or pre-occupation owner, including minor and Free City seats.
    if matches!(kind, RazedCity | LiberatedCity) {
        let mut history = w.state().diplomacy().get(other, owner).history;
        if kind == RazedCity {
            history.cities_razed += 1;
        } else {
            history.cities_liberated += 1;
        }
        w.set_diplomatic_history(other, owner, history);
        if kind == LiberatedCity {
            for index in 0..w.state().players().slot_count() {
                super::agendas::curtin_liberation(w, PlayerId::from_index(index), other);
            }
        }
    }
    if ![owner, other].into_iter().all(|id| {
        w.state()
            .players()
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    }) {
        return;
    }
    if kind == LiberatedCity {
        let mut req = w.state().diplomacy().requirements(owner, other);
        req.liberated_on = Some(w.state().turn());
        w.set_requirements(owner, other, req);
    }
    if kind == RazedCity {
        // CityRazed returns AlwaysMet. A second raze never changes that
        // requirement, even if the original opinion has fully recovered.
        if w.state().diplomacy().get(other, owner).history.cities_razed > 1 {
            return;
        }
    }
    let old = w.state().diplomacy().opinion(owner, other, kind);
    let value = match kind {
        LiberatedCity => kind.def().amount,
        BrokenPledge | KeptPledge | NoPledge | Espionage | CultureBomb | RazedCity => {
            kind.def().incident(old.value)
        }
        _ => unreachable!(),
    };
    w.set_opinion(
        owner,
        other,
        kind,
        OpinionScore {
            value,
            active: kind == LiberatedCity,
            turns_since_change: 0,
        },
    );
}

/// These two ordinary requirement sets reapply only when the equality
/// test changes or the players meet. Anarchy itself emits no enactment.
pub(crate) fn governments(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    let r = w.rules();
    let s = w.state();
    if a == b
        || !s.diplomacy().has_met(a, b)
        || ![a, b].into_iter().all(|id| {
            s.players()
                .get(id)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        })
    {
        return;
    }
    let x = s.players().get(a).unwrap().government;
    let y = s.players().get(b).unwrap().government;
    let same = x == y;
    if s.diplomacy().requirements(a, b).same_government == Some(same) {
        return;
    }
    let value = if x.is_none() || y.is_none() {
        0
    } else {
        // XP2 compares Government_SlotCounts rows, not tiers or total slots.
        let slot_kinds = |gov| {
            let g = r.government(gov);
            [
                g.military_slots,
                g.economic_slots,
                g.diplomatic_slots,
                g.wildcard_slots,
            ]
            .into_iter()
            .filter(|&n| n != 0)
            .count()
        };
        let flat = if !same && slot_kinds(x) == slot_kinds(y) {
            -6
        } else {
            0
        };
        let contribution = |id, gov| {
            let base = r.government(gov).other_government_intolerance;
            if s.players()
                .get(id)
                .unwrap()
                .random_agendas()
                .contains(&Some(c6_rules::RandomAgenda::Ideologue))
            {
                base * 3 + flat
            } else {
                base
            }
        };
        let sum = contribution(a, x) + contribution(b, y);
        if same { -sum / 2 } else { sum }
    };
    for (owner, other) in [(a, b), (b, a)] {
        let mut req = w.state().diplomacy().requirements(owner, other);
        req.same_government = Some(same);
        // Once the contact requirement has fired, enactment switches the hidden
        // agenda immediately, independently of the bilateral intolerance score.
        if w.state()
            .diplomacy()
            .opinion(
                owner,
                other,
                if same {
                    IdeologueDifferent
                } else {
                    IdeologueSame
                },
            )
            .active
        {
            super::agendas::ideologue(w, owner, other, same);
        }
        w.set_requirements(owner, other, req);
        let (current, old) = if same {
            (SameGovernment, DifferentGovernment)
        } else {
            (DifferentGovernment, SameGovernment)
        };
        w.set_opinion(owner, other, old, Default::default());
        w.set_opinion(
            owner,
            other,
            current,
            OpinionScore {
                value,
                active: value != 0,
                turns_since_change: 0,
            },
        );
    }
}

/// PLAYER_ACCEPT_CONVERSION is directed. A non-founder appreciates the
/// founder of the faith followed by a strict majority of its cities.
pub(crate) fn accepted_conversion(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let Some(player) = s.players().get(owner) else {
        return;
    };
    let Some(founder) = s.players().get(other) else {
        return;
    };
    if owner == other
        || player.kind != PlayerKind::Major
        || founder.kind != PlayerKind::Major
        || !s.diplomacy().has_met(owner, other)
        || founder.religion.is_none()
    {
        return;
    }
    let active = player.religion.is_none()
        && player.alive
        && founder.alive
        && crate::progression::culture::majority_religion(s, player) == founder.religion;
    w.set_opinion(
        owner,
        other,
        AcceptedConversion,
        OpinionScore {
            value: i32::from(active) * AcceptedConversion.def().amount,
            active,
            turns_since_change: 0,
        },
    );
}

/// PlayerFoundedOurReligion invalidates only the old and new founders
/// when one of the owner's cities signals a religion or follower change.
pub(crate) fn city_religion(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    before: Option<c6_core::ReligionId>,
    after: Option<c6_core::ReligionId>,
) {
    super::agendas::religious::majority_changed(w, owner);
    for faith in [before, after.filter(|_| before != after)]
        .into_iter()
        .flatten()
    {
        if let Some(religion) = w.state().religions().get(faith) {
            accepted_conversion(w, owner, religion.founder);
        }
    }
}

/// Founding removes the owner's bonus even if no city changed faith.
pub(crate) fn religion_founded(w: &mut WorldMut<'_>, owner: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        accepted_conversion(w, owner, PlayerId::from_index(i));
    }
}

/// MajorPlayers removes a defeated subject and adds it back on revival.
pub(crate) fn major_status_changed(w: &mut WorldMut<'_>, player: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(i);
        accepted_conversion(w, player, other);
        accepted_conversion(w, other, player);
        let s = w.state();
        if player == other
            || ![player, other].into_iter().all(|id| {
                s.players()
                    .get(id)
                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
            })
        {
            continue;
        }
        // Only the beneficiary receives the original signal. Re-adding the
        // liberator to MajorPlayers evaluates the full history for every owner.
        let d = s.diplomacy();
        if d.get(player, other).history.cities_liberated > 0
            || liberated_known_city(s, other, player)
        {
            w.set_opinion(
                other,
                player,
                LiberatedCity,
                OpinionScore {
                    active: true,
                    value: LiberatedCity.def().amount,
                    turns_since_change: 0,
                },
            );
        }
        super::agendas::curtin_liberation(w, other, player);
    }
}

pub(super) fn liberated_known_city(s: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    let d = s.diplomacy();
    s.players().iter().any(|(id, p)| {
        p.alive && d.has_met(owner, id) && d.get(other, id).history.cities_liberated > 0
    })
}
