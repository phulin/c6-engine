//! District adjacency before percentage modifiers. Each stock adjacency row
//! divides and truncates separately (two mines, two mills, two districts...).
use crate::modifiers::{self, EvalContext};
use c6_core::{DistrictKind, EntityId, PlotId, Yields};
use c6_rules::{
    Channel, CompiledRules, DistrictRole::*, Feature, ResourceClass, TargetKind, Terrain, Venue,
};
use c6_state::GameState;

pub fn district_adjacency_yields(
    rules: &CompiledRules,
    state: &GameState,
    district_kind: DistrictKind,
    plot: PlotId,
) -> Yields {
    at_event(rules, state, district_kind, plot, None)
}

// During transfer the last construction signal precedes SetPillaged.
pub(super) fn at_event(
    rules: &CompiledRules,
    state: &GameState,
    district_kind: DistrictKind,
    plot: PlotId,
    restoring: Option<PlotId>,
) -> Yields {
    let b = state.board();
    // Map::Improvement::Yields::GetYieldFrom only enters the district
    // adjacency calculation for an owned site, even for static rows.
    let Some(owner) = b.owner(plot) else {
        return Yields::ZERO;
    };
    let player = state.players().get(owner);
    let def = rules.district(district_kind);
    let role = def.role;
    let unique = def.unique;
    let mut y = Yields::ZERO;
    if let Some(city) = b.city_owner(plot) {
        let mut ctx = EvalContext::for_city(owner, city);
        ctx.plot = Some(plot);
        // GetPlayerYieldFrom indexes dynamic city bonuses by the queried
        // district, including an empty plot before construction begins.
        ctx.production = Some(c6_state::ProductionItem::District {
            kind: district_kind,
            plot,
        });
        y = modifiers::sum_yields(
            rules,
            state,
            TargetKind::City,
            Channel::DistrictAdjacencyFlat,
            &ctx,
        );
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
                let mut ctx = EvalContext::for_player(owner);
                ctx.plot = Some(n);
                bonus += modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::Plot,
                    Channel::HolySiteAdjacency,
                    &ctx,
                );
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
                if p.surveyed_without_resources.contains(n.index()) {
                    continue;
                }
                // GetRevealedResourceType has no entry before discovery.
                // In fog, classify a reported resource using the same survey
                // so changes to the hidden coast cannot affect the preview.
                let (id, terrain) = if b.owner(n) == Some(owner) || p.visible.contains(n.index()) {
                    let Some(id) = b
                        .resource(n)
                        .filter(|&id| state.sees_resource(p, rules.resource(id)))
                    else {
                        continue;
                    };
                    (id, b.terrain(n))
                } else {
                    if !p.discovered.contains(n.index()) {
                        continue;
                    }
                    let memory = &p.remembered[n.index()];
                    if !memory.resource.is_some() {
                        continue;
                    }
                    (memory.resource, memory.terrain)
                };
                let class = rules.resource(id).class;
                bonus += match role {
                    Harbor => i32::from(terrain.is_water() && class != ResourceClass::Artifact),
                    _ if class == ResourceClass::Strategic => quarry_strategic.unwrap_or(1),
                    _ => i32::from(
                        unique && quarry_strategic.is_none() && class != ResourceClass::Artifact,
                    ),
                };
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
