use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_rules::{DistrictRole, Era, Terrain};

pub(crate) fn building(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, kind: BuildingKind) {
    let Some(b) = &r.boosts else { return };
    let owner = w.state().cities().get(city).unwrap().owner;
    let leader = r.leader(w.state().players().get(owner).unwrap().leader);
    let actual = |base| leader.map_or(base, |l| l.building(base));
    for &(base, need, reward) in &b.building {
        if actual(base) != kind {
            continue;
        }
        let s = w.state();
        if cities(s, s.players().get(owner).unwrap())
            .filter(|c| c.has_building(kind))
            .nth(usize::from(need) - 1)
            .is_some()
        {
            fire(r, w, owner, reward);
        }
    }
    let (university, tech) = b.astronomy;
    if actual(university) != kind {
        return;
    }
    let campus = r.building(university).district;
    let campus = leader.map_or(campus, |l| l.district(campus));
    let s = w.state();
    let map = s.board();
    if s.cities()
        .get(city)
        .unwrap()
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .any(|d| {
            d.kind == campus
                && d.completed
                && map
                    .geometry()
                    .neighbors_raw(d.plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|p| map.terrain(p) == Terrain::Mountain)
        })
    {
        boost_tech(r, w, owner, tech);
    }
}

pub(crate) fn district(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: DistrictKind,
    plot: PlotId,
) {
    let Some(b) = &r.boosts else { return };
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    let leader = r.leader(p.leader);
    let mut types = c6_core::BitMask128::EMPTY;
    let mut copies = 0usize;
    for d in cities(s, p)
        .flat_map(|c| &c.districts)
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed)
    {
        if d.kind == kind {
            copies += 1;
        }
        if r.district(d.kind).specialty {
            types.insert(d.kind.index());
        }
    }
    let unique = types.count() as usize;
    for &(base, need, reward) in &b.district {
        if leader.map_or(base, |l| l.district(base)) == kind && copies >= usize::from(need) {
            fire(r, w, owner, reward);
        }
    }
    for (need, reward) in b.specialty {
        if unique >= usize::from(need) {
            fire(r, w, owner, reward);
        }
    }
    let def = r.district(kind);
    if def.replaces.unwrap_or(kind) == b.conservation.0
        && super::super::parks::appeal(r, w.state(), plot) >= 4
    {
        boost_civic(r, w, owner, b.conservation.1);
    }
    if def.role == DistrictRole::Aerodrome {
        airbase(r, w, owner, plot, true);
    }
}

fn airbase(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId, district: bool) {
    let Some(b) = &r.boosts else { return };
    let s = w.state();
    let capital = s
        .players()
        .get(owner)
        .and_then(|p| s.cities().get(p.capital))
        .map_or(0, |c| s.board().continent(c.plot));
    if (!district || capital != 0) && capital != s.board().continent(plot) {
        boost_civic(r, w, owner, b.airbase);
    }
}

pub(crate) fn wonder(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, era: Era) {
    use crate::modifiers::{EvalContext, sum_i32};
    use c6_rules::{Channel, TargetKind};
    let count = |s: &GameState, channel| {
        sum_i32(
            r,
            s,
            TargetKind::Player,
            channel,
            &EvalContext::for_player(owner),
        )
        .max(0) as u8
    };
    // Player::EventManager dispatches original construction to Techs before Culture.
    let tech = count(w.state(), Channel::WonderEraTechBoosts);
    if tech > 0 {
        eurekas(r, w, owner, era, era, Some(tech));
    }
    let civic = count(w.state(), Channel::WonderEraCivicBoosts);
    if civic > 0 {
        inspirations(r, w, owner, era, era, Some(civic));
    }
    let Some(b) = &r.boosts else { return };
    boost_civic(r, w, owner, b.wonder);
    if era >= Era::Classical {
        boost_tech(r, w, owner, b.classical_wonder);
    }
    if era >= Era::Industrial {
        boost_tech(r, w, owner, b.industrial_wonder);
    }
}

/// Construction alone fires the improved-tile count, specific-resource
/// and combined Steel checks. Repair and purchase recheck type counts.
pub(crate) fn improvement(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId, built: bool) {
    let Some(b) = &r.boosts else { return };
    let Some(kind) = w.state().board().improvement(plot) else {
        return;
    };
    if built && let Some(builder) = w.state().board().improvement_owner(plot) {
        if let Some(mut p) = w.player_mut(builder) {
            p.set_improvements_built(p.improvements_built.saturating_add(1));
        }
        if r.improvement(kind).air_slots > 0 {
            airbase(r, w, builder, plot, false);
        }
    }
    let s = w.state();
    let map = s.board();
    let Some(owner) = map.owner(plot) else { return };
    let mut copies = 0usize;
    let mut improved = 0usize;
    for x in territory(s, owner) {
        if let Some(k) = map.improvement(x)
            && !map.is_improvement_pillaged(x)
        {
            copies += usize::from(k == kind);
            improved += usize::from(map.district(x).is_none() && !map.has_camp(x));
        }
    }
    let resource = map.resource(plot).filter(|&id| {
        s.players()
            .get(owner)
            .is_some_and(|p| s.sees_resource(p, r.resource(id)))
    });
    for &(required, need, on_resource, reward) in &b.improvement {
        if kind == required && copies >= usize::from(need) && (!on_resource || resource.is_some()) {
            fire(r, w, owner, reward);
        }
    }
    if built {
        if improved >= 3 {
            boost_civic(r, w, owner, b.improved_tiles);
        }
        for &(id, required, reward) in &b.resource {
            if resource == Some(id) && required == kind {
                fire(r, w, owner, reward);
            }
        }
        steel(r, w, owner);
    }
}
