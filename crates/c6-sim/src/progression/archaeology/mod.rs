mod generation;
pub(crate) use generation::{battle, remember, reveal};

use c6_core::{BuildingKind, EntityId, MovementPoints, PlayerId, ResourceKind, UnitId, UnitKind};
use c6_rules::{CompiledRules, WorkKind};
use c6_state::{
    City, GameState, StandingOrder, WorldMut,
    archaeology::{Artifact, Assignment, Record},
    works::{Slot, Work},
};

fn available(r: &CompiledRules, c: &City, museum: BuildingKind) -> Option<Slot> {
    if !c.has_building(museum) {
        return None;
    }
    (0..r.building(museum).work_slots)
        .map(|index| Slot {
            city: c.id,
            venue: c6_state::works::Venue::Building(museum),
            index,
        })
        .find(|slot| !c.works.iter().any(|w| w.slot == *slot))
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
    let player = s.players().get(actor)?;
    if u.owner != actor
        || u.kind != d.archaeologist
        || a.pending.is_some()
        || s.cities().get(a.city)?.owner != actor
    {
        return None;
    }
    let resource = s.board().resource(u.plot)?;
    if resource != d.antiquity && !(resource == d.shipwreck && player.has_civic(d.heritage)) {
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
    for index in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(index);
        if w.state().players().get(id).is_some_and(|p| {
            p.alive
                && p.discovered.contains(plot.index())
                && [def.antiquity, def.shipwreck].contains(&p.remembered[plot.index()].resource)
        }) {
            w.update_player_sight(id, |p, _, _| {
                p.remembered[plot.index()].resource = ResourceKind::NONE
            });
        }
    }
    // Draw uniformly among the least common definitions in the older era.
    let start = site.oldest() as usize * 5;
    let counts = &w.state().archaeology().created[start..start + 5];
    let min = counts.iter().min().unwrap();
    let mut options = [0; 5];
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
        a.created[kind as usize] += 1;
        a.sites.retain(|site| site.plot != plot);
        a.assignments
            .iter_mut()
            .find(|a| a.unit == unit)
            .unwrap()
            .pending = Some(artifact);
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
            c6_state::diplomacy::PromiseKind::Excavation,
        );
    }
    super::boost_tech(r, w, actor, def.combustion);
    super::ages::record_with_rules(
        r,
        w,
        actor,
        super::ages::Moment::Artifact { first, world_first },
    );
    super::ages::quests::artifact_extracted(r, w, actor);
    w.edit_unit(unit, |u| {
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
        u.standing_order = StandingOrder::None;
    });
    artifact
}

pub fn pending(s: &GameState, actor: PlayerId) -> Option<Assignment> {
    s.archaeology()
        .assignments
        .iter()
        .filter(|a| a.pending.is_some() && s.units().get(a.unit).is_some_and(|u| u.owner == actor))
        .min_by_key(|a| a.unit)
        .copied()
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
) -> Option<Work> {
    let a = pending(w.state(), actor)?;
    let mut artifact = a.pending?;
    artifact.origin = origin;
    let city = w.state().cities().get(a.city)?;
    let slot = available(r, city, a.museum);
    let full = slot.is_none()
        || city
            .works
            .iter()
            .filter(|v| v.slot.venue == c6_state::works::Venue::Building(a.museum))
            .count()
            + 1
            >= r.building(a.museum).work_slots as usize;
    w.edit_archaeology(|data| {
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
        w.edit_works(a.city, |v| v.push(work));
        super::works::inspire_if_themed(r, w, work.slot);
    }
    if full {
        while let Some(unit) = w
            .state()
            .archaeology()
            .assignments
            .iter()
            .find(|v| v.city == a.city)
            .map(|v| v.unit)
        {
            w.delay_unit_death(unit);
        }
    }
    work
}

pub(crate) fn themed(city: &City, museum: BuildingKind) -> bool {
    let mut origins = [PlayerId::NONE; 3];
    let mut era = None;
    let mut count = 0;
    for work in city
        .works
        .iter()
        .filter(|w| w.slot.venue == c6_state::works::Venue::Building(museum))
    {
        let Some(artifact) = work.artifact else {
            return false;
        };
        let oldest = artifact.site.oldest();
        if count == 3 || era.is_some_and(|e| e != oldest) || origins.contains(&artifact.origin) {
            return false;
        }
        origins[count] = artifact.origin;
        count += 1;
        era = Some(oldest);
    }
    count == 3
}
