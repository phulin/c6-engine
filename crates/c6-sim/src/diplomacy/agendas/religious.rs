//! Founding, city majorities and active conversions are separate checks.
use super::*;
use crate::progression::culture::majority_religion;

pub(super) fn zealot(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let value = match p.religion {
        Some(faith) if !p.cities.is_empty() => {
            let majority = majority_religion(s, s.players().get(other).unwrap());
            if majority == Some(faith) { 6 } else { -6 }
        }
        _ => 0,
    };
    record(w, owner, other, Zealot, value);
}

pub(super) fn saladin(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let Some(faith) = s.players().get(owner).unwrap().religion else {
        return;
    };
    let p = s.players().get(other).unwrap();
    let value = if p.religion.is_some() {
        let war = s.players().iter().any(|(id, q)| {
            q.alive
                && q.kind == PlayerKind::Major
                && s.is_at_war(other, id)
                && majority_religion(s, q) == Some(faith)
        });
        if war { -12 } else { -4 }
    } else if s
        .religions()
        .get(faith)
        .and_then(|r| r.worship)
        .and_then(|belief| s.rules().belief(belief).worship_building)
        .is_some_and(|k| {
            p.cities
                .iter()
                .any(|&id| s.cities().get(id).unwrap().has_building(k))
        })
    {
        8
    } else {
        0
    };
    record(w, owner, other, Ayyubid, value);
}

fn received(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let founder = s.players().get(other).unwrap();
    let lead = founder.religion.and_then(|id| {
        if s.players()
            .get(owner)
            .unwrap()
            .cities
            .iter()
            .any(|&c| s.cities().get(c).unwrap().majority_religion() == Some(id))
        {
            Some(High)
        } else if founder
            .religion_progress
            .founded_turn
            .is_some_and(|t| s.turn().saturating_sub(t) >= 10)
        {
            Some(Low)
        } else {
            None
        }
    });
    apply(w, owner, other, [ReligionReceived, ReligionMissing], lead);
}

fn compare(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, check_conversion: bool) {
    let s = w.state();
    let (same, converted) = if s.players().get(owner).unwrap().leader == Some(Leader::Philip) {
        (CounterReformerSame, CounterReformerConverted)
    } else {
        (IntolerantSame, IntolerantConverted)
    };
    let faith = |id| {
        let p = s.players().get(id).unwrap();
        p.religion.or_else(|| majority_religion(s, p))
    };
    let matches = faith(owner).is_some_and(|r| Some(r) == faith(other));
    let encroaching = s
        .diplomacy()
        .get(owner, other)
        .history
        .converted_on
        .is_some();
    record(
        w,
        owner,
        other,
        same,
        if matches { same.def().amount } else { 0 },
    );
    if check_conversion {
        record(
            w,
            owner,
            other,
            converted,
            if encroaching {
                converted.def().amount
            } else {
                0
            },
        );
    }
}

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let mut req = s.diplomacy().requirements(owner, other);
    if req.religion_contact_mature || !known(s, owner, other, 10) {
        return;
    }
    req.religion_contact_mature = true;
    w.set_requirements(owner, other, req);
    if w.state().players().get(owner).unwrap().leader == Some(Leader::Mvemba) {
        received(w, owner, other);
    } else {
        compare(w, owner, other, true);
    }
}

// Mvemba listens only for changes in his own cities. Passing the founding
// delay by itself does not trigger another comparison.
pub(crate) fn majority_changed(w: &mut WorldMut<'_>, owner: PlayerId) {
    if w.state().players().get(owner).unwrap().leader != Some(Leader::Mvemba) {
        return;
    }
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let s = w.state();
        let (id, other, ref req) = s.diplomacy().tracked_pairs()[i];
        if req.religion_contact_mature
            && id == owner
            && s.players().get(other).is_some_and(|p| p.alive)
        {
            received(w, owner, other);
        }
    }
}

pub(crate) fn converted(
    w: &mut WorldMut<'_>,
    victim: PlayerId,
    actor: PlayerId,
    plot: c6_core::PlotId,
) {
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let s = w.state();
        let (owner, other, ref req) = s.diplomacy().tracked_pairs()[i];
        if !req.religion_contact_mature
            || (owner != victim && other != victim)
            || s.players().get(owner).unwrap().leader == Some(Leader::Mvemba)
            || ![owner, other]
                .into_iter()
                .all(|id| s.players().get(id).is_some_and(|p| p.alive))
        {
            continue;
        }
        let check = owner == victim
            && other == actor
            && !s.is_at_war(owner, other)
            && !s.congress().emergencies.iter().any(|e| {
                e.objective == Some(plot) && e.accepting_scores() && e.voting_eligible(owner)
            });
        compare(w, owner, other, check);
    }
}
