//! The Great Works overview addresses the first row of each venue.
//! Its progress label can differ from the actual completed theme.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MuseumProgress {
    pub slots: u8,
    pub occupied: u8,
    pub matching: u8,
    pub themed: bool,
}

/// XP2 PopulateGreatWorkSlot and GreatWorkFitsTheme use the first occupied
/// slot as the reference, independent of insertion or acquisition order.
pub fn museum_progress(
    r: &CompiledRules,
    s: &GameState,
    city: &City,
    building: BuildingKind,
) -> Option<MuseumProgress> {
    let slots = slots(r, city, building);
    if slots == 0 {
        return None;
    }
    let venue = Venue::Building(building);
    let Collection::Dedicated(kind @ (WorkKind::Artifact | WorkKind::Art)) = collection(r, venue)
    else {
        return None;
    };
    let visible = || {
        city.works
            .iter()
            .filter(|w| w.slot.venue == venue && w.slot.index < slots)
    };
    let occupied = visible().count() as u8;
    let automatic = crate::modifiers::has_flag(
        r,
        s,
        c6_rules::RuleFlag::AutomaticTheme,
        &crate::modifiers::EvalContext::for_player(city.owner),
    );
    let themed = themed(r, city, venue) || (automatic && auto_eligible(r, city, venue));
    let matching = if automatic || themed || occupied < 2 {
        occupied
    } else {
        let first = visible().min_by_key(|w| w.slot.index)?;
        if kind == WorkKind::Artifact {
            // A repeated origin anywhere disqualifies every later slot,
            // including otherwise matching artifacts from a third player.
            let duplicate = visible().any(|w| {
                visible().any(|other| {
                    other.slot.index < w.slot.index
                        && other.artifact.map(|a| a.origin) == w.artifact.map(|a| a.origin)
                })
            });
            if duplicate {
                1
            } else {
                let era = |w: &Work| {
                    w.artifact
                        .and_then(|a| c6_rules::archaeology::artifact_era(a.kind))
                };
                visible().filter(|w| era(w) == era(first)).count() as u8
            }
        } else {
            visible()
                .filter(|w| art(w) == art(first) && !duplicate_artist(r, city, w, None))
                .count() as u8
        }
    };
    Some(MuseumProgress {
        slots,
        occupied,
        matching,
        themed,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStatus {
    Available,
    IncompleteMuseum,
    ArtLocked { turns: u32 },
}

/// CanMoveWorkAtAll applies to both the selected work and any displaced work.
pub(super) fn status(r: &CompiledRules, city: &City, work: Work, turn: u32) -> MoveStatus {
    match work.kind {
        WorkKind::Artifact if !full(r, city, work.slot.venue) => MoveStatus::IncompleteMuseum,
        WorkKind::Art if work.movable_on > turn => MoveStatus::ArtLocked {
            turns: work.movable_on - turn,
        },
        _ => MoveStatus::Available,
    }
}

pub fn move_status(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    slot: Slot,
) -> Option<MoveStatus> {
    let city = s.cities().get(slot.city)?;
    if city.owner != actor || slot.index >= capacity(r, city, slot.venue) {
        return None;
    }
    Some(status(r, city, at(s, slot)?, s.turn()))
}
