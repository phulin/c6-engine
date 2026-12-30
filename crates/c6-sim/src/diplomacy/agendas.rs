//! Directed requirements for assigned random agendas. Contact, structure
//! changes and the Stats pass are separate signals in XP2.
use crate::WorldMut;
use crate::state::{GameState, PlayerKind, diplomacy::OpinionScore};
use crate::{economy, modifiers::YieldBatch};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::modifier::opinion::AgendaLead::{self, High, Low};
use c6_rules::{
    CompiledRules, RandomAgenda,
    modifier::opinion::Opinion::{self, *},
};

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

mod civic;
pub(crate) mod districts;
pub(crate) mod environment;
pub(crate) mod strength;
pub(crate) use civic::nationalism;

// PlayerMilitaryStrengthLead converts signed Q8 arguments to float
// before multiplication. The product is not truncated to whole strength.
fn army(a: i32, b: i32) -> Option<AgendaLead> {
    signed_lead(a, b, 5)
}

// PlayerGotGreatPerson uses the same signed ratios with a smaller delta.
fn signed_lead(a: i32, b: i32, minimum: u32) -> Option<AgendaLead> {
    if a.max(b) <= 0 || a.abs_diff(b) < minimum {
        return None;
    }
    if b as f32 >= a as f32 * (307.0 / 256.0) {
        Some(High)
    } else if a as f32 >= b as f32 * (308.0 / 256.0) {
        Some(Low)
    } else {
        None
    }
}

fn advocate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    // Stats counts the past timeline across all classes, including
    // expended people and excluding offers passed by everyone.
    let earned = |player| {
        w.state()
            .great_people()
            .past
            .iter()
            .filter(|entry| entry.recipient.is_some_and(|(id, _)| id == player))
            .count() as i32
    };
    let result = signed_lead(earned(owner), earned(other), 2);
    apply(
        w,
        owner,
        other,
        [GreatPeopleLeading, GreatPeopleLagging],
        result,
    );
}

/// OnGreatPersonCreated invalidates both directions only for the recipient.
/// The ten-turn requirement can still be closed on the threshold turn.
pub(crate) fn refresh_advocates(w: &mut WorldMut<'_>, recipient: PlayerId) {
    let pairs: Vec<_> = w
        .state()
        .diplomacy()
        .tracked_pairs()
        .iter()
        .filter_map(|&(owner, other, req)| {
            (req.advocate_contact_mature && (owner == recipient || other == recipient))
                .then_some((owner, other))
        })
        .collect();
    for (owner, other) in pairs {
        let s = w.state();
        if [owner, other].into_iter().all(|id| {
            s.players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        }) && s
            .players()
            .get(owner)
            .unwrap()
            .random_agendas()
            .contains(&Some(RandomAgenda::GreatPersonAdvocate))
        {
            advocate(w, owner, other);
        }
    }
}

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let agendas = w.state().players().get(owner).unwrap().random_agendas();
    for agenda in agendas.into_iter().flatten() {
        sample(w, owner, other, agenda);
    }
}

fn sample(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, agenda: RandomAgenda) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let q = s.players().get(other).unwrap();
    let d = s.diplomacy();
    let known = s.turn().saturating_sub(d.get(owner, other).met_turn);
    if agenda == RandomAgenda::GreatPersonAdvocate {
        let mut req = d.requirements(owner, other);
        if known >= 10 && !req.advocate_contact_mature {
            req.advocate_contact_mature = true;
            w.set_requirements(owner, other, req);
            advocate(w, owner, other);
        }
        return;
    }
    if known < 30 {
        return;
    }
    let (index, kinds) = match agenda {
        RandomAgenda::StandingArmy => {
            let result = army(p.land_military_strength, q.land_military_strength);
            apply(w, owner, other, [HighStandingArmy, LowStandingArmy], result);
            return;
        }
        RandomAgenda::FunLoving => {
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
        RandomAgenda::Industrialist => (0, [HighIndustry, LowIndustry]),
        RandomAgenda::Devout => (1, [HighFaith, LowFaith]),
        _ => return,
    };
    let a = p.agenda_yields_q8[index];
    let b = q.agenda_yields_q8[index];
    apply(w, owner, other, kinds, lead(a, b, 5, 115));
}

/// Stats::DoTurnActivate follows the turn-start comparison. These are
/// summed city yields, excluding empire-level income and overflow.
pub(crate) fn stats(w: &mut WorldMut<'_>, actor: PlayerId) {
    let r = w.rules();
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    // Industrialist can first attach at Nationalism. Its initial comparison
    // needs both players' previous Stats even if no opening draw used them.
    if p.kind != PlayerKind::Major {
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
pub(crate) fn structure(w: &mut WorldMut<'_>, city: CityId) {
    let r = w.rules();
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
            .is_some_and(|p| p.alive && p.random_agendas().contains(&Some(RandomAgenda::FunLoving)))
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

#[test]
fn standing_army_uses_signed_float_ratios_and_whole_delta() {
    assert_eq!(army(0, 4), None);
    assert_eq!(army(0, 5), Some(High));
    assert_eq!(army(256, 306), None);
    assert_eq!(army(256, 307), Some(High));
    assert_eq!(army(307, 256), None);
    assert_eq!(army(308, 256), Some(Low));
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_advocate_bounds() {
    let pair: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["end"]["turn"], 243);
    // The graph records Mali alone. Bound the counts compatible with
    // Babylon and Norway's negative scores without choosing either count.
    let mali = pair["graphs"]["GREATPEOPLEEARNED"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry[1].as_f64().unwrap())
        .sum::<f64>();
    assert_eq!(mali, 43.0);
    assert_eq!(signed_lead(35, mali as i32, 2), Some(High));
    assert_eq!(signed_lead(36, mali as i32, 2), None);
    assert_eq!(GreatPeopleLeading.def().amount, -6);
}
