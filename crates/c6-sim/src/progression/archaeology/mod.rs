mod generation;
pub(crate) use generation::{battle, remember, reveal};

use crate::WorldMut;
use crate::{
    GameEvent,
    diplomacy::intelligence::gossip::{self, Gossip},
};
use c6_core::{BuildingKind, EntityId, PlayerId, PlotId, ResourceKind, UnitId, UnitKind};
use c6_rules::{
    CompiledRules, WorkKind,
    archaeology::{ARTIFACTS_PER_ERA, artifact_era},
};
use crate::state::{
    City, GameState, StandingOrder,
    archaeology::{Artifact, Assignment, Excavation, Record},
    works::{Slot, Work},
};

/// Resources::OnDistrictConstructed removes an artifact only if the
/// district owner can now see it. The archaeology list survives both
/// construction and excavation. A live deposit gates further extraction.
pub(crate) fn district_completed(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: c6_core::PlotId,
) {
    let s = w.state();
    if let Some(kind) = s.board().resource(plot)
        && r.resource(kind).class == c6_rules::ResourceClass::Artifact
        && s.board().owner(plot) == Some(owner)
        && s.players()
            .get(owner)
            .is_some_and(|p| s.sees_resource(p, r.resource(kind)))
    {
        w.set_resource(plot, ResourceKind::NONE);
    }
}

fn available(r: &CompiledRules, c: &City, museum: BuildingKind) -> Option<Slot> {
    if !c.has_building(museum) {
        return None;
    }
    let venue = crate::state::works::Venue::Building(museum);
    let size = r.building(museum).work_slots;
    let rows = c.venues.iter().filter(|&&v| v == venue).count().max(1);
    // GetFreeSlot scans every row but returns the within-row offset.
    (0..rows * usize::from(size))
        .filter_map(|i| u8::try_from(i).ok())
        .find(|&i| {
            !c.works
                .iter()
                .any(|w| w.slot.venue == venue && w.slot.index == i)
        })
        .map(|index| Slot {
            city: c.id,
            venue,
            index: index % size,
        })
}

pub(crate) fn can_train(r: &CompiledRules, s: &GameState, c: &City, kind: UnitKind) -> bool {
    let Some(def) = r.archaeology.filter(|a| a.archaeologist == kind) else {
        return true;
    };
    c.has_operating_building(def.museum)
        && available(r, c, def.museum).is_some()
        && !s.archaeology().assignments.iter().any(|a| a.city == c.id)
}

pub(crate) fn assign(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: c6_core::CityId,
    kind: UnitKind,
    unit: UnitId,
) {
    if let Some(def) = r.archaeology.filter(|a| a.archaeologist == kind) {
        let owner = w.state().cities().get(city).unwrap().owner;
        let citizen = crate::diplomacy::intelligence::citizen(r, w, owner, false);
        w.edit_archaeology(|a| {
            a.assignments.push(Assignment {
                citizen,
                city,
                unit,
                museum: def.museum,
                pending: None,
            })
        });
    }
}

fn deposit(r: &CompiledRules, s: &GameState, actor: PlayerId, plot: PlotId) -> bool {
    let Some(d) = r.archaeology else { return false };
    let resource = s.board().resource(plot);
    resource == Some(d.antiquity)
        || (resource == Some(d.shipwreck)
            && s.players()
                .get(actor)
                .is_some_and(|p| p.has_civic(d.heritage)))
}

/// Archaeology::GetActivationPlots checks placement on discovered plots.
/// Unlike starting an extraction, previewing destinations does not require
/// an idle excavator or a free museum slot. Travel is a separate order.
pub fn activation_plots<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
    id: UnitId,
    range: Option<u16>,
) -> impl Iterator<Item = PlotId> + 'a {
    let unit = s
        .units()
        .get(id)
        .filter(|u| u.owner == actor && r.archaeology.is_some_and(|d| d.archaeologist == u.kind));
    unit.into_iter().flat_map(move |u| {
        let known = &s.players().get(actor).unwrap().discovered;
        let global = range
            .is_none()
            .then_some(known)
            .into_iter()
            .flat_map(|plots| plots.iter_ones().map(PlotId::from_index));
        let nearby = range
            .into_iter()
            .flat_map(move |radius| s.board().geometry().neighborhood(u.plot, radius))
            .filter(move |&p| known.contains(p.index()));
        global.chain(nearby).filter(move |&p| {
            deposit(r, s, actor, p) && crate::movement::placement::valid_at(r, s, u, p)
        })
    })
}

/// Excavation is permitted on foreign land. The peacetime incursion is
/// recorded independently of which civilization is later credited.
pub fn extractable(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Record> {
    let d = r.archaeology?;
    let u = s.units().get(unit)?;
    let a = s.archaeology().assignment(unit)?;
    if u.owner != actor
        || u.kind != d.archaeologist
        || a.pending.is_some()
        || s.cities().get(a.city)?.owner != actor
    {
        return None;
    }
    if !deposit(r, s, actor, u.plot) {
        return None;
    }
    s.archaeology().site(u.plot)
}

pub(crate) fn extract(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    unit: UnitId,
    site: Record,
    events: &mut Vec<GameEvent>,
) -> Artifact {
    let def = r.archaeology.unwrap();
    let plot = site.plot;
    let turn = w.state().turn();
    let water = w.state().board().terrain(plot).is_water();
    let incursion = w
        .state()
        .board()
        .owner(plot)
        .filter(|&owner| owner != actor && !w.state().is_at_war(actor, owner));
    w.set_resource(plot, ResourceKind::NONE);
    // ExtractArtifact::Start sends the owner a blocking notification
    // before assigning a Great Work or dispatching OnArtifactExtracted.
    events.push(GameEvent::ArtifactChoiceRequired { player: actor });
    // Draw uniformly among the least common definitions in the older era.
    let start = site.oldest() as usize * ARTIFACTS_PER_ERA;
    let created = w.state().archaeology().definition_counts();
    let counts = &created[start..start + ARTIFACTS_PER_ERA];
    let min = counts.iter().min().unwrap();
    let mut options = [0; ARTIFACTS_PER_ERA];
    let mut count = 0;
    for (offset, n) in counts.iter().enumerate() {
        if n == min {
            options[count] = (start + offset) as u8;
            count += 1;
        }
    }
    let kind = options[w.gameplay_rng().draw_index(count)];
    let artifact = Artifact {
        site,
        kind,
        turn,
        origin: site.actor,
    };
    let previous = &w.state().archaeology().shipwreck_firsts;
    let first = water && !previous.contains(&actor);
    let world_first = first && previous.is_empty();
    w.edit_archaeology(|a| {
        let assignment = a.assignments.iter_mut().find(|a| a.unit == unit).unwrap();
        assignment.pending = Some(artifact);
        a.excavations.push(Excavation {
            artifact,
            excavator: actor,
            citizen: assignment.citizen,
        });
        if let Some(owner) = incursion {
            a.incursions.push((owner, actor, turn));
        }
        if first {
            a.shipwreck_firsts.push(actor);
        }
    });
    if let Some(owner) = incursion {
        crate::diplomacy::statements::incursion(
            w,
            owner,
            actor,
            crate::state::diplomacy::PromiseKind::Excavation,
        );
    }
    events.push(GameEvent::ArtifactExtracted { unit, artifact });
    // XP2 registers the gossip handler before the boost manager. A
    // completing Eureka can itself publish technology gossip.
    if w.state().players().get(actor).unwrap().kind == crate::state::PlayerKind::Major {
        gossip::notify(w, Gossip::Artifact(kind), actor, None);
    }
    super::ages::quests::artifact_extracted(r, w, actor);
    super::ages::record_with_rules(
        r,
        w,
        actor,
        super::ages::Moment::Artifact { first, world_first },
    );
    super::boost_tech(r, w, actor, def.combustion);
    w.edit_unit(unit, |u| {
        // ExtractArtifact completes in Start even when issued in HOLD.
        u.standing_order = if u.movement.is_zero() {
            StandingOrder::Skip
        } else {
            StandingOrder::None
        };
    });
    // FinishMoves synchronizes the formation only for a nonzero debit.
    crate::movement::finish_unit_moves(w, unit);
    artifact
}

pub fn pending(s: &GameState, actor: PlayerId) -> Option<Assignment> {
    let archaeology = s.archaeology();
    if !archaeology.assignments.iter().any(|a| a.pending.is_some()) {
        return None;
    }
    // GetNextExtractingArchaeologistID walks the owner's recycled slots.
    s.players()
        .get(actor)?
        .units_in_slot_order()
        .find_map(|unit| {
            archaeology
                .assignment(unit)
                .filter(|a| a.pending.is_some())
                .copied()
        })
}

pub fn choices(s: &GameState, actor: PlayerId) -> impl Iterator<Item = PlayerId> {
    pending(s, actor)
        .and_then(|a| a.pending)
        .into_iter()
        .flat_map(|a| {
            [
                Some(a.site.actor),
                a.site
                    .opponent
                    .map(|(id, _)| id)
                    .filter(|&id| id != a.site.actor),
            ]
            .into_iter()
            .flatten()
        })
}

pub(crate) fn choose(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    origin: PlayerId,
    events: &mut Vec<GameEvent>,
) -> Option<Work> {
    let a = pending(w.state(), actor)?;
    let pending = a.pending?;
    // SetGreatWorkPlayer precedes the placement attempt. Several excavators
    // can be waiting, and assignment order need not match creation order.
    let mut artifact = pending;
    artifact.origin = origin;
    let city = w.state().cities().get(a.city)?;
    let slot = available(r, city, a.museum);
    w.edit_archaeology(|data| {
        let row = data
            .excavations
            .iter_mut()
            .find(|row| row.artifact == pending)
            .expect("pending artifact was registered on extraction");
        row.artifact.origin = origin;
        data.assignments
            .iter_mut()
            .find(|v| v.unit == a.unit)
            .unwrap()
            .pending = None
    });
    let work = slot.map(|slot| Work {
        authorship: None,
        artifact: Some(artifact),
        kind: WorkKind::Artifact,
        creator: a.unit,
        slot,
        movable_on: artifact.turn,
        relic: None,
    });
    if let Some(work) = work {
        w.edit_works(a.city, |v| {
            v.retain(|old| old.slot != work.slot);
            v.push(work);
        });
        super::works::report_placement(r, w, work.slot, events, GameEvent::ArtifactPlaced { work });
    }
    if available(r, w.state().cities().get(a.city)?, a.museum).is_none() {
        // CHOOSE_ARTIFACT_PLAYER retires every unit assigned to the
        // filled home city, in the owner's recycled slot order.
        let retiring: Vec<_> = w
            .state()
            .players()
            .get(actor)?
            .units_in_slot_order()
            .filter(|&id| {
                w.state()
                    .archaeology()
                    .assignment(id)
                    .is_some_and(|v| v.city == a.city)
            })
            .collect();
        for unit in retiring {
            events.push(GameEvent::UnitDisbanded {
                player: actor,
                unit,
            });
            // Recompute the surviving formation before delayed destruction.
            crate::movement::change_escort(r, w, unit, None);
            w.delay_unit_death(unit);
        }
    }
    work
}

pub(crate) fn themed(city: &City, museum: BuildingKind) -> bool {
    let mut origins = c6_core::BitMask64::EMPTY;
    let mut era = None;
    for work in city
        .works
        .iter()
        .filter(|w| w.slot.venue == crate::state::works::Venue::Building(museum))
    {
        let Some(artifact) = work.artifact else {
            return false;
        };
        // The excavation record selects a pool at discovery. The museum
        // compares the era on each displayed Great Work definition.
        let Some(displayed) = artifact_era(artifact.kind) else {
            return false;
        };
        if era.is_some_and(|e| e != displayed) {
            return false;
        }
        if artifact.origin.is_some() && !origins.insert(artifact.origin.index()) {
            return false;
        }
        era = Some(displayed);
    }
    era.is_some()
}
