use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_rules::{
    DistrictRole, Era, Terrain,
    boosts::{DistrictTrigger as D, ImprovementTrigger as I},
};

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
    let counts = DistrictCounts::owned(r, w.state(), owner, None);
    counts.check(r, w, owner, kind, plot);
}

struct DistrictCounts {
    copies: [u16; 128],
    specialties: c6_core::BitMask128,
}

impl DistrictCounts {
    fn owned(r: &CompiledRules, s: &GameState, owner: PlayerId, exclude: Option<CityId>) -> Self {
        let mut counts = Self {
            copies: [0; 128],
            specialties: c6_core::BitMask128::EMPTY,
        };
        let p = s.players().get(owner).unwrap();
        for d in cities(s, p)
            .filter(|c| Some(c.id) != exclude)
            .flat_map(|c| &c.districts)
            .filter_map(|&id| s.districts().get(id))
            .filter(|d| d.completed)
        {
            counts.add(r, d.kind);
        }
        counts
    }

    fn add(&mut self, r: &CompiledRules, kind: DistrictKind) {
        self.copies[kind.index()] += 1;
        if r.district(kind).specialty {
            self.specialties.insert(kind.index());
        }
    }

    fn check(
        &self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,
        owner: PlayerId,
        kind: DistrictKind,
        plot: PlotId,
    ) {
        // OnDistrictConstructed fires for surviving sites rebuilt on
        // transfer as well as original construction, before boost checks.
        crate::diplomacy::quests::complete(
            r,
            w,
            owner,
            c6_state::quests::Quest::ZoneDistrict(kind),
        );
        let Some(b) = &r.boosts else { return };
        let leader = r.leader(w.state().players().get(owner).unwrap().leader);
        let def = r.district(kind);
        for &(trigger, reward) in &b.district {
            let earned = match trigger {
                D::Copies(base, need) => {
                    leader.map_or(base, |l| l.district(base)) == kind
                        && self.copies[kind.index()] >= u16::from(need)
                }
                D::SpecialtyTypes(need) => self.specialties.count() as usize >= usize::from(need),
                D::Appeal(base, minimum) => {
                    def.replaces.unwrap_or(kind) == base
                        && super::super::parks::appeal(r, w.state(), plot) >= minimum
                }
                D::ForeignAirbase => {
                    def.role == DistrictRole::Aerodrome && foreign(w.state(), owner, plot, true)
                }
            };
            if earned {
                fire(r, w, owner, reward);
            }
        }
    }
}

/// XP2 recreates districts one at a time, then copies all surviving
/// buildings before dispatching their signals in definition order.
pub(crate) fn restored(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    use c6_state::works::Venue;
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let mut counts = DistrictCounts::owned(r, s, owner, Some(city));
    let mut structures: Vec<_> = c
        .buildings
        .iter_ones()
        .map(|i| {
            let def = &r.buildings[i];
            (def.collection_index, Venue::Building(def.kind))
        })
        .collect();
    structures.extend(
        r.wonders
            .iter()
            .filter(|d| s.wonder_city(d.kind) == Some(city))
            .map(|d| (d.collection_index, Venue::Wonder(d.kind))),
    );
    structures.sort_unstable_by_key(|&(index, _)| index);
    for id in c.districts.clone() {
        let Some(d) = w.state().districts().get(id).filter(|d| d.completed) else {
            continue;
        };
        if r.district(d.kind).role != DistrictRole::Center {
            counts.add(r, d.kind);
            counts.check(r, w, owner, d.kind, d.plot);
        }
    }
    // CheckNumWonders listens to every building, including the first
    // non-wonder after the complete list has been copied.
    let mut has_wonder = structures
        .iter()
        .any(|(_, v)| matches!(v, Venue::Wonder(_)));
    for (_, venue) in structures {
        if has_wonder && let Some(b) = &r.boosts {
            boost_civic(r, w, owner, b.wonder);
            has_wonder = false;
        }
        match venue {
            Venue::Building(kind) => {
                super::super::ages::quests::building(r, w, owner, r.building(kind));
                building(r, w, city, kind);
            }
            Venue::Wonder(kind) => wonder_triggers(r, w, owner, r.wonder(kind).era),
        }
    }
}

fn foreign(s: &GameState, owner: PlayerId, plot: PlotId, district: bool) -> bool {
    let capital = s
        .players()
        .get(owner)
        .and_then(|p| s.cities().get(p.capital))
        .map_or(0, |c| s.board().continent(c.plot));
    (!district || capital != 0) && capital != s.board().continent(plot)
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
    wonder_triggers(r, w, owner, era);
}

/// Copied wonders still dispatch the construction signal. Only original
/// construction runs the two random grants above.
pub(crate) fn wonder_triggers(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, era: Era) {
    let Some(b) = &r.boosts else { return };
    boost_civic(r, w, owner, b.wonder);
    if era >= Era::Industrial {
        boost_tech(r, w, owner, b.industrial_wonder);
    }
    if era >= Era::Classical {
        boost_tech(r, w, owner, b.classical_wonder);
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
        if r.improvement(kind).air_slots > 0
            && foreign(w.state(), builder, plot, false)
            && let Some(&(_, reward)) = b
                .district
                .iter()
                .find(|(trigger, _)| *trigger == D::ForeignAirbase)
        {
            fire(r, w, builder, reward);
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
    for &(trigger, reward) in &b.improvement {
        let earned = match trigger {
            I::ImprovedTiles(need) => built && improved >= usize::from(need),
            I::Copies(required, need, on_resource) => {
                kind == required
                    && copies >= usize::from(need)
                    && (!on_resource || resource.is_some())
            }
            I::Resource(id, required) => built && resource == Some(id) && required == kind,
        };
        if earned {
            fire(r, w, owner, reward);
        }
    }
    if built {
        steel(r, w, owner);
    }
}
