//! Directed requirements for assigned random agendas. Contact, structure
//! changes and the Stats pass are separate signals in XP2.
use crate::{economy, modifiers::YieldBatch};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::modifier::opinion::AgendaLead::{self, High, Low};
use c6_rules::{
    CompiledRules, OpeningAgenda,
    modifier::opinion::Opinion::{self, *},
};
use c6_state::{GameState, PlayerKind, WorldMut, diplomacy::OpinionScore};

/// PlayerYieldLead and PlayerHappinessLead take AsInt *before* abs.
/// The two signed ratios floor independently when parsed as Q8.
fn lead(a: i64, b: i64, delta: i64, ratio: i64) -> Option<AgendaLead> {
    if a.max(b) <= 0 || ((a - b) >> 8).abs() < delta {
        return None;
    }
    let high = ratio * 256 / 100;
    let low = (ratio * 256 + 99) / 100;
    if b >= a * high >> 8 {
        Some(High)
    } else if a >= b * low >> 8 {
        Some(Low)
    } else {
        None
    }
}

fn apply(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    kinds: [Opinion; 2],
    sample: Option<AgendaLead>,
) {
    for (kind, sign) in kinds.into_iter().zip([High, Low]) {
        let active = sample == Some(sign);
        w.set_opinion(
            owner,
            other,
            kind,
            OpinionScore {
                active,
                value: if active { kind.def().amount } else { 0 },
                recovery_turns: 0,
            },
        );
    }
}

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let Some(agenda) = p.opening_agenda else {
        return;
    };
    let d = s.diplomacy();
    if s.turn().saturating_sub(d.get(owner, other).met_turn) < 30 {
        return;
    }
    let (index, kinds) = match agenda {
        OpeningAgenda::FunLoving => {
            let mut req = d.requirements(owner, other);
            if !req.agenda_contact_mature {
                req.agenda_contact_mature = true;
                w.set_requirements(owner, other, req);
                apply(
                    w,
                    owner,
                    other,
                    [HighHappiness, LowHappiness],
                    req.happiness_lead,
                );
            }
            return;
        }
        OpeningAgenda::Industrialist => (0, [HighIndustry, LowIndustry]),
        OpeningAgenda::Devout => (1, [HighFaith, LowFaith]),
        _ => return,
    };
    let a = p.agenda_yields_q8[index];
    let b = s.players().get(other).unwrap().agenda_yields_q8[index];
    apply(w, owner, other, kinds, lead(a, b, 5, 115));
}

/// Stats::DoTurnActivate follows the turn-start comparison. These are
/// summed city yields, excluding empire-level income and overflow.
pub(crate) fn stats(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    if p.kind != PlayerKind::Major
        || !s.players().iter().any(|(_, q)| {
            matches!(
                q.opening_agenda,
                Some(OpeningAgenda::Industrialist | OpeningAgenda::Devout)
            )
        })
    {
        return;
    }
    let mut batch = YieldBatch::new(r, s);
    let mut totals = [0; 2];
    for &city in &p.cities {
        let y = economy::opening_yields(&mut batch, city);
        totals[0] += y.production_q8;
        totals[1] += y.income.faith;
    }
    if totals != p.agenda_yields_q8 {
        w.player_mut(actor).unwrap().set_agenda_yields_q8(totals);
    }
}

fn happiness(r: &CompiledRules, s: &GameState, player: PlayerId) -> Option<i64> {
    let cities = &s.players().get(player)?.cities;
    if cities.is_empty() {
        return None;
    }
    let sum: i64 = cities
        .iter()
        .map(|&id| economy::happiness_index(economy::city_net_amenities(r, s, id)) as i64)
        .sum();
    Some(sum * 256 / cities.len() as i64)
}

/// Only building construction, destruction, pillage changes and district
/// construction/destruction invalidate the cached happiness comparison.
pub(crate) fn structure(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(player) = w.state().cities().get(city).map(|c| c.owner) else {
        return;
    };
    let count = w.state().players().slot_count();
    for index in 0..count {
        let owner = PlayerId::from_index(index);
        if !w
            .state()
            .players()
            .get(owner)
            .is_some_and(|p| p.alive && p.opening_agenda == Some(OpeningAgenda::FunLoving))
        {
            continue;
        }
        let a = happiness(r, w.state(), owner);
        for i in 0..count {
            let other = PlayerId::from_index(i);
            if other == owner || (player != owner && player != other) {
                continue;
            }
            let s = w.state();
            if !s
                .players()
                .get(other)
                .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
            {
                continue;
            }
            let mut req = s.diplomacy().requirements(owner, other);
            let sample = a
                .zip(happiness(r, s, other))
                .and_then(|(a, b)| lead(a, b, 2, 130));
            if sample == req.happiness_lead {
                continue;
            }
            req.happiness_lead = sample;
            w.set_requirements(owner, other, req);
            if req.agenda_contact_mature {
                apply(w, owner, other, [HighHappiness, LowHappiness], sample)
            }
        }
    }
}

#[test]
fn directed_agenda_thresholds() {
    assert_eq!(lead(0, 0, 2, 130), None);
    assert_eq!(lead(3 * 256, 4 * 256, 2, 130), None);
    assert_eq!(lead(3 * 256, 4 * 256 + 1, 2, 130), Some(High));
    assert_eq!(lead(4 * 256 + 1, 3 * 256, 2, 130), None);
    assert_eq!(lead(6 * 256, 4 * 256, 2, 130), Some(Low));
    assert_eq!(lead(100 * 256, 100 * 294 - 1, 5, 115), None);
    assert_eq!(lead(100 * 256, 100 * 294, 5, 115), Some(High));
    assert_eq!(lead(100 * 294, 100 * 256, 5, 115), None);
    assert_eq!(lead(100 * 295, 100 * 256, 5, 115), Some(Low));
}
