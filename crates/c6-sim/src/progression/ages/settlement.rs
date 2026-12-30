//! Historic moments triggered by founding, growth and construction.
//! Transfers, repairs and later changes to adjacency do not trigger them.
use super::{Moment, record_with_rules as record};
use crate::WorldMut;
use c6_core::{BuildingKind, CityId, DistrictKind, PlayerId, PlotId};
use c6_rules::{CompiledRules, DistrictRole, Terrain};
use crate::state::{MomentKey as Key, PlayerKind};

pub(crate) fn founded(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, plot: PlotId) {
    let s = w.state();
    let owner = s.players().get(actor).unwrap();
    if owner.kind != PlayerKind::Major {
        return;
    }
    let b = s.board();
    let largest = s
        .players()
        .iter()
        .filter(|(id, p)| *id != actor && p.alive && p.kind == PlayerKind::Major)
        .map(|(_, p)| p.cities.len())
        .max()
        .unwrap_or_default();
    let leads = largest > 0 && owner.cities.len() >= largest + 3;
    let continent = b.continent(plot);
    let overseas = continent != 0
        && owner.cities.len() >= 2
        && owner
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
            .all(|c| c.plot == plot || b.continent(c.plot) != continent);
    let harsh = matches!(
        b.terrain(plot),
        Terrain::Desert | Terrain::Snow | Terrain::Tundra
    );
    let mut wonder = None;
    let mut river = false;
    let mut volcano = false;
    for n in b.geometry().neighborhood(plot, 2) {
        // Only the last natural wonder in neighborhood order is considered.
        wonder = b.natural_wonder(n).or(wonder);
        river |= b.floodplain(n).is_some();
        // CityBuiltMomentDispatcher overwrites the candidate on every
        // volcanic plot. GetVolcanoType returns no name for natural
        // wonders (including the second rim) and undiscovered volcanoes.
        if b.feature(n) == c6_rules::Feature::Volcano {
            volcano = b.natural_wonder(n).is_none()
                && s.climate()
                    .disasters
                    .volcanoes
                    .iter()
                    .any(|v| v.plot == n && v.named);
        }
    }
    let rival = s.cities().iter().any(|(_, c)| {
        c.owner != actor
            && owner.discovered.contains(c.plot.index())
            && s.players()
                .get(c.owner)
                .is_some_and(|p| p.kind == PlayerKind::Major)
            && s.diplomacy().has_met(actor, c.owner)
            && b.geometry().distance(plot, c.plot) <= 5
    });
    for event in [
        leads.then_some(Moment::First(Key::LargestByThreeCities)),
        wonder.map(|k| Moment::First(Key::SettledNearWonder(k))),
        rival.then_some(Moment::SettledNearRival),
        river.then_some(Moment::First(Key::SettledNearFloodplain)),
        volcano.then_some(Moment::First(Key::SettledNearVolcano)),
        overseas.then_some(Moment::SettledNewContinent),
        harsh.then_some(Moment::SettledHarshTerrain),
    ]
    .into_iter()
    .flatten()
    {
        record(r, w, actor, event);
    }
}

pub(crate) fn growth(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, old: u16) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    // A jump spanning multiple milestones awards only the highest.
    if let Some(size) = [25, 20, 15, 10]
        .into_iter()
        .find(|&k| old < k && c.population >= k)
    {
        record(r, w, c.owner, Moment::First(Key::CitySize(size)));
    }
}

pub(crate) fn building(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, kind: BuildingKind) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let def = r.building(kind);
    let unique = def.unique
        && s.players()
            .get(owner)
            .unwrap()
            .unique_buildings
            .contains(kind.index());
    let base = def.replaces.map_or(def, |k| r.building(k));
    let full = base.completes_district
        && c.districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .any(|d| d.completed && r.district(d.kind).replaces.unwrap_or(d.kind) == base.district);
    if unique {
        record(r, w, owner, Moment::First(Key::UniqueBuilding(kind)));
    }
    if full {
        record(r, w, owner, Moment::First(Key::FullDistrict(base.district)));
    }
}

pub(crate) fn district(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: DistrictKind,
    plot: PlotId,
) {
    use DistrictRole::*;
    let d = r.district(kind);
    let s = w.state();
    // High adjacency and neighborhood compare the exact district type.
    // Replacements can earn the unique district moment instead.
    let key = if d.unique {
        if !s
            .players()
            .get(owner)
            .unwrap()
            .unique_districts
            .contains(kind.index())
        {
            return;
        }
        Key::UniqueDistrict(kind)
    } else {
        match d.role {
            Neighborhood => Key::Neighborhood,
            Canal => Key::Canal,
            Campus | HolySite | TheaterSquare | Harbor | CommercialHub | IndustrialZone => {
                let y = crate::economy::district_adjacency_yields(r, s, kind, plot);
                let qualifies = match d.role {
                    Campus => y.science >= 300,
                    HolySite => y.faith >= 300,
                    TheaterSquare => y.culture >= 300,
                    Harbor | CommercialHub => y.gold >= 400,
                    IndustrialZone => y.production >= 400,
                    _ => false,
                };
                if !qualifies {
                    return;
                }
                Key::HighAdjacency(kind)
            }
            _ => return,
        }
    };
    record(r, w, owner, Moment::First(key));
}

pub(crate) fn improvement(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    let s = w.state();
    let b = s.board();
    let (Some(kind), Some(owner)) = (b.improvement(plot), b.improvement_owner(plot)) else {
        return;
    };
    let d = r.improvement(kind);
    let unique = d.civilization.is_some_and(|civ| {
        r.leader(s.players().get(owner).unwrap().leader)
            .is_some_and(|l| l.civilization == civ)
    });
    let y = s.climate().disasters.fertility(plot);
    let fertile = b.city_owner(plot).is_some()
        && [y.food, y.production, y.gold, y.science, y.culture, y.faith]
            .into_iter()
            .any(|n| n > 0);
    if unique {
        record(r, w, owner, Moment::First(Key::UniqueImprovement(kind)));
    }
    if fertile {
        record(r, w, owner, Moment::First(Key::DisasterFertility));
    }
    let key = if r.industry.as_ref().is_some_and(|i| i.kind == kind) {
        Key::Industry
    } else if r.industry.as_ref().is_some_and(|i| i.corporation == kind) {
        Key::Corporation
    } else if d.seaside_resort {
        Key::SeasideResort
    } else if d.tunnel {
        Key::MountainTunnel
    } else if d.renewable_power > 0 {
        Key::RenewableEnergy
    } else {
        return;
    };
    record(r, w, owner, Moment::First(key));
}
