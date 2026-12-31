//! District adjacency before percentage modifiers. Each stock adjacency row
//! divides and truncates separately (two mines, two mills, two districts...).
use crate::modifiers::Evaluation;
use crate::state::{GameState, Player};
use crate::visibility::PlotKnowledge;
use c6_core::{DistrictKind, EntityId, PlotId, Yields};
use c6_rules::{Channel, DistrictRole::*, Feature, ResourceClass, TargetKind, Terrain, Venue};

pub fn district_adjacency_yields(
    state: &GameState,
    district_kind: DistrictKind,
    plot: PlotId,
) -> Yields {
    let calculate = || at_event(state, district_kind, plot, None);
    if state.board().owner(plot).is_some()
        && state
            .board()
            .district(plot)
            .and_then(|id| state.districts().get(id))
            .is_some_and(|d| d.kind == district_kind)
    {
        state.tile(plot).adjacency
    } else {
        calculate()
    }
}

// During transfer the last construction signal precedes SetPillaged.
pub(super) fn at_event(
    state: &GameState,
    district_kind: DistrictKind,
    plot: PlotId,
    restoring: Option<PlotId>,
) -> Yields {
    let Some(owner) = state.board().owner(plot) else {
        return Yields::ZERO;
    };
    district_adjacency_for(state, owner, district_kind, plot, restoring)
}
pub fn district_adjacency_for(
    state: &GameState,
    owner: c6_core::PlayerId,
    district_kind: DistrictKind,
    plot: PlotId,
    restoring: Option<PlotId>,
) -> Yields {
    let rules = state.rules();
    let b = state.board();
    let player = state.players().get(owner);
    let def = rules.district(district_kind);
    let role = def.role;
    let unique = def.unique;
    let mut y = Yields::ZERO;
    if let Some(city) = b.city_owner(plot) {
        let mut ctx = Evaluation::for_city_as(state, owner, city);
        ctx.plot = Some(plot);
        // GetPlayerYieldFrom indexes dynamic city bonuses by the queried
        // district, including an empty plot before construction begins.
        ctx = ctx.producing(crate::state::ProductionItem::District {
            kind: district_kind,
            plot,
        });
        y = ctx.sum_yields(TargetKind::City, Channel::DistrictAdjacencyFlat);
    }
    if let Some((amount, _)) = def.adjacent_district_culture {
        let count = b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter(|&n| {
                b.owner(n) == Some(owner)
                    && b.district(n)
                        .and_then(|id| state.districts().get(id))
                        .is_some_and(|d| d.completed && !d.pillaged)
            })
            .count();
        y.culture += 100 * amount * count as i32;
    }
    if !matches!(
        role,
        Campus | HolySite | CommercialHub | Harbor | IndustrialZone | TheaterSquare
    ) {
        return y;
    }

    let leader = player.and_then(|p| rules.leader(p.leader));
    let full = leader.is_some_and(|l| {
        l.full_district_adjacency || (role == HolySite && l.full_holy_site_adjacency)
    });
    let pair_improvement = leader.and_then(|l| l.district_pair_improvement);
    let quarry_strategic = def.quarry_strategic_production.map(i32::from);
    let mut districts = 0;
    let mut bonus = 0;
    let mut features = 0;
    let mut farms = 0;
    let mut mines = 0;
    let mut mills = 0;
    for n in b
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        // Dynamic improvement rows count even pillaged or foreign mines.
        if pair_improvement.is_some() && pair_improvement == b.improvement(n) {
            districts += 1;
        }
        // OtherDistrictAdjacent requires the same owner. Named district
        // bonuses only check completion and pillage, even across borders.
        if let Some(d) = b.district(n).and_then(|id| state.districts().get(id))
            && d.completed
        {
            // The dynamic district replacement checks completion even
            // when pillaged. The named and ordinary rows require operation.
            let operating = !d.pillaged || restoring == Some(n);
            districts += i32::from(
                pair_improvement.is_none() && b.owner(n) == Some(owner) && (full || operating),
            );
            if operating {
                let adj = rules.district(d.kind);
                bonus += match (role, adj.role) {
                    (_, Government) => 1,
                    (CommercialHub, Harbor) if !unique => 2,
                    (CommercialHub, HolySite) if unique => 2,
                    (Harbor, Center) => 2,
                    (IndustrialZone, _) if quarry_strategic.is_some() => 0,
                    (IndustrialZone, Aqueduct | Dam | Canal) if !unique || !adj.unique => 2,
                    (IndustrialZone, CommercialHub) if unique && !adj.unique => 2,
                    (TheaterSquare, Center) if unique => 1,
                    (TheaterSquare, _)
                        if (!unique || !adj.unique)
                            && matches!(adj.venue, Some(Venue::Arena | Venue::WaterPark)) =>
                    {
                        2
                    }
                    _ => 0,
                };
            }
        }
        let landmark = b.landmark(n);
        let pools = i32::from(landmark.is_some_and(|site| site.thermal_pools));
        match role {
            Campus if !unique => {
                bonus += i32::from(b.terrain(n) == Terrain::Mountain) + 2 * pools;
                bonus += 2 * i32::from(
                    matches!(b.feature(n), Feature::Reef | Feature::GeothermalFissure)
                        || landmark.is_some_and(|site| site.barrier_reef),
                );
                features += i32::from(
                    b.feature(n) == Feature::Rainforest
                        && !leader.is_some_and(|l| l.replaces_rainforest_science),
                );
            }
            Campus => {
                if let Some((farm, plantation)) = def.science_improvements {
                    bonus += 2 * (pools + i32::from(landmark.is_some_and(|s| s.barrier_reef)));
                    // Static named improvements may be foreign. Pillaged
                    // copies contribute nothing to either row.
                    if let Some(k) = b.improvement(n)
                        && !b.is_improvement_pillaged(n)
                    {
                        farms += i32::from(k == farm);
                        bonus += 2 * i32::from(k == plantation);
                    }
                }
            }
            HolySite => {
                bonus += i32::from(b.terrain(n) == Terrain::Mountain)
                    + pools
                    + 2 * i32::from(landmark.is_some());
                features += i32::from(b.feature(n) == Feature::Woods);
                let mut ctx = Evaluation::for_player(state, owner);
                ctx.plot = Some(n);
                bonus += ctx.sum_i32(TargetKind::Plot, Channel::HolySiteAdjacency);
            }
            CommercialHub => bonus += 2 * pools,
            TheaterSquare => {
                bonus += 2 * (pools + i32::from(state.completed_wonder_at(n).is_some()))
            }
            IndustrialZone | Harbor => {
                if role == IndustrialZone
                    && (!unique || quarry_strategic.is_some())
                    && let Some(imp) = b.improvement(n)
                    && !b.is_improvement_pillaged(n)
                {
                    let tile = rules.improvement(imp);
                    if quarry_strategic.is_none() {
                        mines += i32::from(tile.mine);
                        mills += i32::from(tile.lumber_mill);
                    }
                    bonus += i32::from(tile.quarry) * quarry_strategic.unwrap_or(1);
                }
                let Some(p) = player else { continue };
                let deposit = district_resource(state, p, n, p.plot_knowledge(n));
                bonus += resource_bonus(def, deposit);
            }
            _ => {}
        }
    }
    bonus += match role {
        Campus if unique && def.science_improvements.is_none() => 4 - districts,
        TheaterSquare if unique => districts,
        _ if full => districts,
        _ => districts / 2,
    };
    bonus += farms / 2 + features / 2 + mines / 2 + mills / 2;
    match role {
        Campus => y.science += bonus * 100,
        HolySite => y.faith += bonus * 100,
        CommercialHub => y.gold += (bonus + 2 * i32::from(b.has_any_river(plot))) * 100,
        Harbor => y.gold += bonus * 100,
        IndustrialZone => y.production += bonus * 100,
        TheaterSquare => y.culture += bonus * 100,
        _ => unreachable!(),
    }
    y
}

/// The resource layer is revealed independently of the live coastline.
fn district_resource(
    s: &GameState,
    owner: &Player,
    plot: PlotId,
    known: PlotKnowledge,
) -> Option<(ResourceClass, bool)> {
    let r = s.rules();
    let b = s.board();
    if b.owner(plot) == Some(owner.id) || known.visible {
        let res = r.resource(b.resource(plot)?);
        known
            .reports(s, owner, res)
            .then(|| (res.class, b.terrain(plot).is_water()))
    } else if known.discovered && known.memory.resource.is_some() {
        Some((
            r.resource(known.memory.resource).class,
            b.terrain(plot).is_water(),
        ))
    } else {
        None
    }
}

fn resource_bonus(def: &c6_rules::DistrictDef, deposit: Option<(ResourceClass, bool)>) -> i32 {
    let Some((class, water)) = deposit else {
        return 0;
    };
    match def.role {
        Harbor => i32::from(water && class != ResourceClass::Artifact),
        IndustrialZone if class == ResourceClass::Strategic => {
            def.quarry_strategic_production.map_or(1, i32::from)
        }
        IndustrialZone => i32::from(
            def.unique
                && def.quarry_strategic_production.is_none()
                && class != ResourceClass::Artifact,
        ),
        _ => 0,
    }
}

pub(crate) fn resource_dependents(
    s: &GameState,
    viewer: c6_core::PlayerId,
    plot: PlotId,
    old: PlotKnowledge,
    new: PlotKnowledge,
) -> [PlotId; 7] {
    let r = s.rules();
    let b = s.board();
    let owner = s.players().get(viewer).unwrap();
    let before = district_resource(s, owner, plot, old);
    let after = district_resource(s, owner, plot, new);
    // Improvements count reported deposits even under fog, but use
    // actual terrain. Districts use the last survey of both layers.
    let changed = b.resource(plot).map(|k| r.resource(k)).filter(|res| {
        (old.discovered && old.reports(s, owner, res))
            != (new.discovered && new.reports(s, owner, res))
    });
    if before == after && changed.is_none() {
        return [PlotId::NONE; 7];
    }
    let mut affected = [PlotId::NONE; 7];
    if b.owner(plot) == Some(viewer) && before.is_some() != after.is_some() {
        // VisibleResource on the deposit itself.
        affected[6] = plot;
    }
    for (slot, p) in affected.iter_mut().zip(b.geometry().neighbors_raw(plot)) {
        if p.is_none() || b.owner(p) != Some(viewer) {
            continue;
        }
        if let Some(d) = b.district(p).and_then(|id| s.districts().get(id)) {
            let def = r.district(d.kind);
            if resource_bonus(def, before) != resource_bonus(def, after) {
                *slot = p;
            }
        }
        if let Some(res) = changed
            && let Some(k) = b.improvement(p)
            && !b.is_improvement_pillaged(p)
            && r.improvement(k).adjacency.iter().any(|row| {
                super::yields::matches_resource(row.neighbor, res.class, b.terrain(plot).is_water())
                    && super::yields::adjacency_active(owner, row)
            })
        {
            *slot = p;
        }
    }
    affected
}
