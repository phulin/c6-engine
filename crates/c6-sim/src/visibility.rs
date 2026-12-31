//! Zero-allocation BitSet sight calculation, fog-of-war updates, and first-contact discovery.

#[cfg(test)]
mod civvis_sight;
pub(crate) mod contacts;
mod forecast;
#[cfg(test)]
mod oracle;
mod rays;
pub use forecast::projected_sight;
pub(crate) use forecast::scout_counts;
pub(crate) mod units;
use crate::WorldMut;
use crate::progression::ages::exploration::Discoveries;
use crate::runtime::SimRuntime;
use crate::state::{Board, GameState, Player, RememberedPlot};
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId};
use c6_rules::CompiledRules;

/// Computes visible tiles from a single observer plot with `sight` radius,
/// honoring Civ VI hill elevation and Woods/Rainforest/Mountain line-of-sight blocking.
/// Stock radii use only stack storage and precomputed inward rays.
fn visit_sight(board: &Board, origin: PlotId, sight: u32, visit: impl FnMut(usize, bool)) {
    visit_levels(
        board,
        origin,
        sight,
        rays::elevation(board.terrain(origin), board.is_hills(origin)),
        |p| rays::level(board, p),
        visit,
    )
}

fn visit_levels(
    board: &Board,
    origin: PlotId,
    sight: u32,
    eye: u8,
    height_at: impl Fn(PlotId) -> u8,
    mut visit: impl FnMut(usize, bool),
) {
    let geom = board.geometry();
    visit(origin.index(), true);
    if sight == 0 {
        return;
    }
    let ring1 = geom.neighbors_raw(origin);
    for p in ring1 {
        let Some(p) = p.into_option() else { continue };
        visit(p.index(), true);
    }
    if sight == 1 {
        return;
    }
    // Unroll the frequent radius-two case. Either inward ray may reveal
    // the tile, including a target rising above a lower obstruction.
    if sight == 2 && !rays::near_seam(geom, origin, sight) {
        for (dir, p) in ring1.into_iter().enumerate() {
            if p.is_none() {
                continue;
            }
            let level = height_at(p);
            let next = geom.neighbors_raw(p);
            for n in [next[(dir + 5) % 6], next[dir], next[(dir + 1) % 6]] {
                if n.is_some() && (level <= eye || height_at(n) > level) {
                    visit(n.index(), false);
                }
            }
        }
        return;
    }
    rays::visit(board, origin, sight, eye, height_at, &mut |i| {
        visit(i, false)
    });
}

#[inline]
fn elevation(
    rules: &CompiledRules,
    board: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
    p: PlotId,
    previous: Option<units::geometry::Previous>,
) -> u8 {
    if units::geometry::district_at(board, districts, p, previous)
        .is_some_and(|d| d.elevated(rules))
    {
        1
    } else {
        let tile = units::terrain_at(board, p, previous);
        rays::elevation(tile.terrain, tile.hills)
    }
}

fn remembered_elevation(r: &CompiledRules, m: &RememberedPlot) -> u8 {
    if m.district_kind.is_some() {
        let def = r.district(m.district_kind);
        if def.role == c6_rules::DistrictRole::Center
            || def.defensible
                && m.navigation & (RememberedPlot::DISTRICT_ACTIVE | RememberedPlot::NO_GARRISON)
                    == RememberedPlot::DISTRICT_ACTIVE
        {
            return 1;
        }
    }
    rays::elevation(m.terrain, m.hills)
}

/// Snapshot a live plot into a compact `RememberedPlot` with strategic
/// resources redacted if `player` hasn't unlocked their reveal tech.
#[inline]
pub fn snapshot_plot_for_player(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    plot: PlotId,
) -> RememberedPlot {
    snapshot(
        rules,
        state.board(),
        state.districts(),
        state.resource_visibility(player_id),
        plot,
    )
}

mod survey;
pub(crate) use survey::{grant_map, grant_pair, reveal_capital, survey_world};

/// Resources::RevealResourceOnVisibleTiles updates the resource layer
/// throughout explored territory, even outside current sight.
pub(crate) fn reveal_resource(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    resource: &c6_rules::ResourceDef,
) {
    let mut owned = Vec::new();
    owned.extend(refresh_resource(w, actor, resource));
    // XP2 fires the plot signal before sending the owner notification.
    // A nested Eureka may itself complete another technology.
    for plot in owned {
        if resource.class == c6_rules::ResourceClass::Strategic {
            crate::economy::stockpile::discover(w, actor, plot, resource.kind);
        }
        crate::progression::boosts::resource_revealed(w, actor, resource.kind, plot);
    }
}

pub(crate) fn refresh_resource(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    resource: &c6_rules::ResourceDef,
) -> Vec<PlotId> {
    let mut updates = Vec::new();
    if let Some(p) = w.players().get(actor) {
        for i in p.discovered.iter_ones() {
            let plot = PlotId::from_index(i);
            if w.board().resource(plot) == Some(resource.kind) {
                let mut memory = p.remembered[i];
                memory.resource = resource.kind;
                updates.push((plot, memory, w.board().owner(plot) == Some(actor)));
            }
        }
    }
    let mut owned = Vec::new();
    for (plot, memory, is_owned) in updates {
        w.remember_plot(actor, plot, memory);
        if is_owned {
            owned.push(plot);
        }
    }
    w.reconcile_post_reports(actor, false);
    owned
}

/// One observer's report. Sight gains change all four layers together.
#[derive(Clone, Copy)]
pub(crate) struct PlotKnowledge {
    pub visible: bool,
    pub discovered: bool,
    pub surveyed_without_resources: bool,
    pub memory: RememberedPlot,
}

impl Player {
    pub(crate) fn plot_knowledge(&self, plot: PlotId) -> PlotKnowledge {
        let i = plot.index();
        PlotKnowledge {
            visible: self.visible.contains(i),
            discovered: self.discovered.contains(i),
            surveyed_without_resources: self.surveyed_without_resources.contains(i),
            memory: self.remembered[i],
        }
    }
}

impl PlotKnowledge {
    /// Visual refreshes can change terrain while the resource layer is
    /// still empty from a prior zero-count survey.
    #[inline]
    pub(crate) fn refresh(
        &mut self,
        rules: &CompiledRules,
        state: &GameState,
        p: &Player,
        plot: PlotId,
    ) {
        let resources = state.resource_visibility(p.id).expect("live observer");
        let b = state.board();
        let mut memory = snapshot(rules, b, state.districts(), Some(resources), plot);
        if p.kind == crate::state::PlayerKind::CityState
            && self.visible
            && let Some(kind) = b.resource(plot)
            && !resources.sees_without_patron(rules.resource(kind))
        {
            // UpdateSuzerain and the patron's research do not dispatch
            // UpdateRevealedAt for the donor. Keep its explicit layer until
            // a new sight transition, deposit change or its own research.
            memory.resource = self.memory.resource;
        } else if self.surveyed_without_resources {
            memory.resource = c6_core::ResourceKind::NONE;
        }
        self.memory = memory;
    }

    /// A patron can make a resource extractable before the city-state has
    /// received a plot report. Its last report can also outlive the patron.
    pub(crate) fn reports(
        &self,
        state: &GameState,
        player: &Player,
        resource: &c6_rules::ResourceDef,
    ) -> bool {
        if player.kind == crate::state::PlayerKind::CityState && self.discovered {
            return self.memory.resource == resource.kind;
        }
        !self.surveyed_without_resources && state.sees_resource(player, resource)
    }
}

/// GetRevealedResourceType on owned or currently visible plots.
/// Overlapping sight does not fill a prior survey's empty resource layer.
#[inline]
pub(crate) fn live_resource_report(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    plot: PlotId,
) -> Option<c6_core::ResourceKind> {
    let resource = state.board().resource(plot)?;
    let known = player.plot_knowledge(plot);
    ((state.board().owner(plot) == Some(player.id) || known.visible)
        && known.reports(state, player, rules.resource(resource)))
    .then_some(resource)
}

#[inline]
fn snapshot(
    rules: &CompiledRules,
    b: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
    p: Option<crate::state::entities::ResourceVisibility>,
    plot: PlotId,
) -> RememberedPlot {
    let mut resource = b.resource(plot).unwrap_or(c6_core::ResourceKind::NONE);
    if resource.is_some()
        && (rules.resource(resource).reveal_tech.is_some()
            || rules.resource(resource).reveal_civic.is_some())
        && !p.is_some_and(|pl| pl.sees_resource(rules.resource(resource)))
    {
        resource = c6_core::ResourceKind::NONE;
    }
    let district = b.district(plot).and_then(|did| districts.get(did));
    let district_kind = district.map_or(c6_core::DistrictKind::NONE, |d| d.kind);
    let (river, cliff) = b.edge_masks(plot);
    let mut navigation = river as u16 | ((cliff as u16) << 6);
    if b.has_camp(plot) {
        navigation |= RememberedPlot::BARBARIAN_CAMP;
    }
    if district.is_some_and(|d| d.completed && !d.pillaged) {
        navigation |= RememberedPlot::DISTRICT_ACTIVE;
        if district.is_some_and(|d| d.max_hp <= 0 && rules.district(d.kind).defensible) {
            navigation |= RememberedPlot::NO_GARRISON;
        }
    }
    let owner_slot = b
        .owner(plot)
        .map_or(RememberedPlot::NONE_OWNER, |o| o.raw() as u8);
    RememberedPlot {
        navigation,
        terrain: b.terrain(plot),
        feature: b.feature(plot),
        hills: b.is_hills(plot),
        improvement_pillaged: b.is_improvement_pillaged(plot),
        route: b.route(plot),
        pillaged_route: if b.is_route_pillaged(plot) {
            b.route_tier(plot)
        } else {
            c6_core::RouteTier::None
        },
        owner_slot,
        resource,
        improvement: b
            .improvement(plot)
            .unwrap_or(c6_core::ImprovementKind::NONE),
        district_kind,
        district_complete: district.is_some_and(|d| d.completed),
        district_city: district.map(|d| d.city),
        wonder_pillaged: b.wonder(plot).is_some_and(|k| b.wonder_pillaged(k)),
        wonder: b.wonder(plot).unwrap_or(c6_core::WonderKind::NONE),
    }
}

pub(crate) fn through_features(
    rules: &CompiledRules,
    state: &GameState,
    u: &crate::state::Unit,
) -> bool {
    crate::modifiers::has_ability(rules, state, u, c6_rules::RuleFlag::SeeThroughFeatures)
}

fn unit_sight(
    board: &Board,
    origin: PlotId,
    sight: u32,
    eye: u8,
    through: bool,
    source: &c6_rules::UnitDef,
    terrain: impl Fn(PlotId) -> crate::state::reports::SightTerrain,
    mut visit: impl FnMut(usize, bool),
) {
    // XP2 enumerates each ring clockwise starting one step northeast
    // of the previous northwest corner. Order matters for introductions.
    if sight == 0 {
        return;
    }
    visit(origin.index(), true);
    for p in board.geometry().neighbors_raw(origin) {
        if p.is_some() {
            visit(p.index(), true);
        }
    }
    if sight == 1 {
        return;
    }
    rays::scan::<true>(
        board,
        origin,
        sight,
        eye,
        |p| {
            if source.flags.unobstructed_view {
                0
            } else {
                let tile = terrain(p);
                rays::height(
                    tile.terrain,
                    tile.hills,
                    tile.feature,
                    board.landmark(p),
                    through,
                )
            }
        },
        &mut |i| {
            // Beyond the first ring hidden detection also requires the
            // source's native domain to match the target terrain.
            let detected = source.flags.detects_concealed
                && match source.domain {
                    c6_rules::Domain::Land => !terrain(PlotId::from_index(i)).terrain.is_water(),
                    c6_rules::Domain::Sea => terrain(PlotId::from_index(i)).terrain.is_water(),
                    c6_rules::Domain::Air => false,
                };
            visit(i, detected);
        },
    );
}

/// A spotter can reveal the target but cannot remove intervening terrain.
/// Observed queries use last-known elevation, even for hypothetical origins.
/// As with sight paths, the same target may be visited along two clear rays.
pub(crate) fn fire_arc(
    r: &CompiledRules,
    s: &GameState,
    observer: &Player,
    origin: PlotId,
    range: u32,
    through: bool,
    mut hit: impl FnMut(usize),
) {
    let b = s.board();
    let i = origin.index();
    let high = if observer.visible.contains(i) {
        elevation(r, b, s.districts(), origin, None)
    } else {
        remembered_elevation(r, &observer.remembered[i])
    };
    visit_levels(
        b,
        origin,
        range,
        high,
        |p| {
            let j = p.index();
            if observer.visible.contains(j) {
                rays::height(
                    b.terrain(p),
                    b.is_hills(p),
                    b.feature(p),
                    b.landmark(p),
                    through,
                )
            } else if observer.discovered.contains(j) {
                let m = observer.remembered[j];
                rays::height(m.terrain, m.hills, m.feature, b.landmark(p), through)
            } else {
                u8::MAX
            }
        },
        |j, _| {
            if j != i && observer.discovered.contains(j) {
                hit(j)
            }
        },
    );
}

pub(crate) fn clear_shot(
    r: &CompiledRules,
    s: &GameState,
    observer: &Player,
    origin: PlotId,
    target: PlotId,
    unit: Option<&crate::state::Unit>,
) -> bool {
    let distance = s.board().geometry().distance(origin, target);
    if distance <= 1 {
        return true;
    }
    let mut clear = false;
    fire_arc(
        r,
        s,
        observer,
        origin,
        distance,
        unit.is_some_and(|u| through_features(r, s, u)),
        |i| clear |= i == target.index(),
    );
    clear
}

pub fn sight_range(rules: &CompiledRules, state: &GameState, unit: &crate::state::Unit) -> u32 {
    let extra = crate::modifiers::unit_bonus(rules, state, unit, c6_rules::Channel::SightRange);
    (rules.unit(unit.kind).sight as i32 + extra).max(0) as u32
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct SightCount {
    pub(crate) visible: u32,
    pub(crate) detected: u32,
}

/// Detection is an additional layer of sight, not a global visibility grant.
#[inline]
pub fn sees_unit(r: &CompiledRules, s: &GameState, p: &Player, u: &crate::state::Unit) -> bool {
    let i = u.plot.index();
    if !p.visible.contains(i) {
        return false;
    }
    p.id == u.owner
        || (foreign_visible_with_detection(r, u)
            && (p.detection.contains(i)
                || s.unit_grants(u.id).concealment_forfeited
                || !(r.unit(u.kind).flags.concealed
                    || crate::modifiers::has_ability(r, s, u, c6_rules::RuleFlag::Concealed))))
}

/// XP2's TeamVisibility flag is exclusive to the spy. Even the first
/// ring of a detector cannot reveal another owner's spy.
pub(crate) fn foreign_visible_with_detection(r: &CompiledRules, u: &crate::state::Unit) -> bool {
    !r.unit(u.kind).flags.spy
}

pub(crate) fn allied_sight(
    rules: &CompiledRules,
    state: &GameState,
    a: PlayerId,
    b: PlayerId,
) -> bool {
    state
        .diplomacy()
        .get(a, b)
        .sight(state.game_speed())
        .resolve(|| alliance_trait(rules, state, a, b))
}
pub(crate) fn alliance_trait(
    rules: &CompiledRules,
    state: &GameState,
    a: PlayerId,
    b: PlayerId,
) -> bool {
    [a, b].into_iter().any(|id| {
        crate::modifiers::Evaluation::for_player(rules, state, id)
            .has_flag(c6_rules::RuleFlag::ShareAllianceSight)
    })
}

/// A patrol's base may be in fog while its deployed tile is visible, or vice versa.
pub fn observed_units<'a>(
    world: crate::World<'a>,
    player: &'a Player,
) -> impl Iterator<Item = (&'a crate::state::Unit, PlotId)> + 'a {
    let state = world.state;
    world
        .state
        .visible_units(&player.visible)
        .filter_map(move |id| {
            let u = state.units().get(id)?;
            sees_unit(world.rules, state, player, u).then_some((u, u.plot))
        })
}

fn shares_with(rules: &CompiledRules, state: &GameState, owner: PlayerId) -> BitMask64 {
    let mut recipients = BitMask64::EMPTY;
    // Permanent teams and hostile emergencies have no associated deal.
    // Incremental sight must use the same direct recipients as a rebuild.
    for (ally, p) in state.players().iter() {
        if ally != owner
            && p.alive
            && p.kind == crate::state::PlayerKind::Major
            && state.diplomacy().get(owner, ally).sight_blockers == 0
            && allied_sight(rules, state, owner, ally)
        {
            recipients.insert(ally.index());
        }
    }
    if state
        .players()
        .get(owner)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        && let Some(major) = state.suzerain(owner)
        && state.diplomacy().get(owner, major).sight_blockers == 0
    {
        recipients.insert(major.index());
    }
    recipients
}

pub(crate) fn recipients(rules: &CompiledRules, state: &GameState, dirty: BitMask64) -> BitMask64 {
    let mut targets = dirty;
    for i in dirty.iter_ones() {
        targets.0 |= shares_with(rules, state, PlayerId::from_index(i)).0;
    }
    targets
}

fn rebuild_paths(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    paths: &mut [SightCount],
    visible: &mut BitSet,
    detection: &mut BitSet,
    sources: &[Option<units::Footprint>],
    mut contacts: Option<&mut contacts::Batch>,
) -> Vec<c6_core::DistrictId> {
    let mut districts_seen = Vec::new();
    let mut discoveries = contacts
        .as_ref()
        .and_then(|_| Discoveries::start(state, player.id));
    paths.fill(SightCount::default());
    visible.clear();
    detection.clear();
    let mut order = [0usize; 64];
    let mut add =
        |i: usize, detect: bool, unit: Option<c6_core::UnitId>, donor: PlayerId, source: PlotId| {
            order[donor.index()] += 1;
            if paths[i].visible == 0
                && !player.visible.contains(i)
                && let Some(batch) = &mut contacts
            {
                let discovery = discoveries.as_mut().and_then(|found| {
                    found.observe(
                        |j| player.discovered.contains(j) || visible.contains(j),
                        state.board(),
                        i,
                        true,
                        unit,
                    )
                });
                batch.view(donor, source, i, order[donor.index()], discovery);
                if unit.is_some()
                    && let Some(d) = state.board().district(PlotId::from_index(i))
                {
                    districts_seen.push(d);
                }
            }
            paths[i].visible += 1;
            visible.insert(i);
            if detect {
                paths[i].detected += 1;
                detection.insert(i);
            }
        };
    // Share direct sources only. A friend's allies cannot relay their sight.
    let mut donors = BitMask64::bit(player.id.index());
    add_sources(rules, state, player, sources, &mut add);
    if player.kind == crate::state::PlayerKind::Major {
        for (id, source) in state.players().iter() {
            if !source.alive
                || id == player.id
                || state.diplomacy().get(id, player.id).sight_blockers != 0
            {
                continue;
            }
            if allied_sight(rules, state, player.id, id)
                || (source.kind == crate::state::PlayerKind::CityState
                    && state.effective_envoys(player.id, id) >= 3
                    && state.suzerain(id) == Some(player.id))
            {
                donors.insert(id.index());
                // Shared vision counts for exploration but only the direct
                // observer earns unit experience.
                add_sources(rules, state, source, sources, |i, d, _, donor, origin| {
                    add(i, d, None, donor, origin)
                });
            }
        }
    }
    // XP2 copies explicit hidden counts even on plots with zero sight.
    for donor in donors.iter_ones() {
        let source = state.players().get(PlayerId::from_index(donor)).unwrap();
        for &(plot, count) in &source.retained_detection {
            paths[plot.index()].detected += count;
            detection.insert(plot.index());
        }
    }
    districts_seen
}

fn add_sources(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    sources: &[Option<units::Footprint>],
    mut add: impl FnMut(usize, bool, Option<c6_core::UnitId>, PlayerId, PlotId),
) {
    for &id in &player.units {
        if let Some(Some(f)) = sources.get(id.index()) {
            for &(plot, d) in &f.plots {
                add(plot.index(), d, Some(id), player.id, f.source.plot);
            }
        } else if let Some(u) = state.units().get(id).filter(|u| u.plot.is_some()) {
            // A detached scenario or the test oracle has no live index.
            units::geometry::visit(
                rules,
                state,
                crate::state::UnitInstance::Unit(id),
                units::Source::resolve(rules, state, u),
                |i, d| add(i, d, Some(id), player.id, u.plot),
            );
        }
    }
    units::stationed_spies(rules, state, player, |key, src| {
        units::geometry::visit(rules, state, key, src, |i, d| {
            add(i, d, None, player.id, src.plot)
        });
    });
    add_rings(state, player, add);
}
fn add_rings(
    state: &GameState,
    player: &Player,
    mut add: impl FnMut(usize, bool, Option<c6_core::UnitId>, PlayerId, PlotId),
) {
    for &plot in state.board().outside_improvements() {
        if state.board().improvement_owner(plot) == Some(player.id) {
            visit_sight(state.board(), plot, 1, |i, _| {
                add(i, false, None, player.id, PlotId::from_index(i))
            });
        }
    }
    for &id in &player.cities {
        if let Some(city) = state.cities().get(id) {
            for &plot in &city.territory {
                // Foreign-controlled sites are already in outside_improvements.
                // Domestic ones supply a second count, even when pillaged.
                let domestic = state.board().improvement_owner(plot) == Some(player.id);
                visit_sight(state.board(), plot, 1, |i, _| {
                    add(i, false, None, player.id, PlotId::from_index(i));
                    if domestic {
                        add(i, false, None, player.id, PlotId::from_index(i));
                    }
                });
            }
        }
    }
}

/// Visibility itself is unchanged for these players. Preserve the old
/// snapshot under fog, and apply each observer's resource reveal rules.
pub(crate) fn refresh_memory(world: &mut WorldMut<'_>, observers: BitMask64, plots: &[PlotId]) {
    let rules = world.rules();
    for i in observers.iter_ones() {
        let player = PlayerId::from_index(i);
        for &plot in plots {
            let Some(p) = world.players().get(player) else {
                break;
            };
            if p.visible.contains(plot.index()) {
                let mut known = p.plot_knowledge(plot);
                known.refresh(rules, world.state(), p, plot);
                world.set_plot_knowledge(player, plot, known);
            }
        }
        world.reconcile_post_reports(player, false);
    }
}

/// Full refresh for structural changes and fresh runtimes.
pub fn refresh_player_mask(world: &mut WorldMut<'_>, player_mask: BitMask64) {
    refresh_changed(world, player_mask, player_mask);
}

/// Rebuild the affected footprints. Warm observers with unchanged reveal
/// techs only need snapshots of new sight and edited, still-visible plots.
pub(crate) fn refresh_changed(world: &mut WorldMut<'_>, player_mask: BitMask64, rescan: BitMask64) {
    let rules = world.rules();
    let (state, runtime) = world.split();
    let plots = state.board().plot_count();
    units::geometry::rebuild_units(rules, state, &mut runtime.unit_sight, player_mask);
    runtime
        .sight_paths
        .resize_with(state.players().slot_count(), Vec::new);
    let mut batch = std::mem::take(&mut runtime.scratch.introductions);
    for idx in player_mask.iter_ones() {
        let (state, runtime) = world.split();
        let pid = PlayerId::from_index(idx);
        let Some(player) = state.players().get(pid).filter(|p| p.alive) else {
            continue;
        };
        let paths = &mut runtime.sight_paths[idx];
        let all = paths.len() != plots || rescan.contains(idx) || runtime.cold.contains(idx);
        paths.resize(plots, SightCount::default());
        let visible = &mut runtime.scratch.sight_buf;
        let detection = &mut runtime.scratch.detection_buf;
        let districts_seen = rebuild_paths(
            rules,
            state,
            player,
            paths,
            visible,
            detection,
            &runtime.unit_sight,
            Some(&mut batch),
        );
        batch.collect(state, pid);
        let mut paths = std::mem::take(paths);
        let visible = std::mem::take(visible);
        let mut detection = std::mem::take(detection);
        let mut offsets = world
            .players()
            .get(pid)
            .map_or_else(Vec::new, |p| p.detection_offsets.clone());
        units::detection::refresh_offsets(&mut offsets, &mut paths, &mut detection);
        world.replace_detection(pid, detection.clone(), offsets);
        let old_visible = world
            .players()
            .get(pid)
            .map(|p| p.visible.clone())
            .unwrap_or_default();
        for i in old_visible.difference(&visible) {
            world.set_plot_visible(pid, PlotId::from_index(i), false);
        }
        for i in visible.iter_ones() {
            let plot = PlotId::from_index(i);
            let gained = !old_visible.contains(i);
            if gained || all {
                world.observe_plot(pid, plot, gained);
            } else if !world.players().get(pid).unwrap().discovered.contains(i) {
                world.set_plot_discovered(pid, plot, true);
            }
        }
        world.reconcile_post_reports(pid, false);
        let rt = world.runtime_mut();
        rt.cold.remove(idx);
        rt.sight_paths[idx] = paths;
        rt.scratch.sight_buf = visible;
        rt.scratch.detection_buf = detection;
        for district in districts_seen {
            crate::combat::history::revealed(world, pid, district);
        }
    }
    batch.finish(world, player_mask);
    world.runtime_mut().scratch.introductions = batch;
}

/// Recreate only derived counts when loading a snapshot. No discoveries or RNG.
pub(crate) fn hydrate(r: &CompiledRules, s: &GameState, rt: &mut SimRuntime) {
    let n = s.board().plot_count();
    units::geometry::rebuild_units(r, s, &mut rt.unit_sight, BitMask64(u64::MAX));
    for (id, p) in s.players().iter().filter(|(_, p)| p.alive) {
        let row = &mut rt.sight_paths[id.index()];
        row.resize(n, SightCount::default());
        rebuild_paths(
            r,
            s,
            p,
            row,
            &mut rt.scratch.sight_buf,
            &mut rt.scratch.detection_buf,
            &rt.unit_sight,
            None,
        );
        units::detection::refresh_offsets(
            &mut p.detection_offsets.clone(),
            row,
            &mut rt.scratch.detection_buf,
        );
        if rt.scratch.sight_buf != p.visible
            || rt.scratch.detection_buf != p.detection
            || s.units().iter().any(|(_, u)| {
                u.plot.is_some()
                    && u.owner != id
                    && p.visible.contains(u.plot.index())
                    && s.players()
                        .get(u.owner)
                        .is_some_and(|other| other.alive && other.human_difficulty.is_none())
                    && !s.diplomacy().has_met(id, u.owner)
            })
            || p.visible.iter_ones().any(|i| {
                let plot = PlotId::from_index(i);
                let mut expected = snapshot_plot_for_player(r, s, id, plot);
                if p.surveyed_without_resources.contains(i)
                    || (p.kind == crate::state::PlayerKind::CityState
                        && (p.remembered[i].resource.is_none()
                            || s.board().resource(plot) == Some(p.remembered[i].resource)))
                {
                    expected.resource = p.remembered[i].resource;
                }
                expected != p.remembered[i]
            })
        {
            rt.cold.insert(id.index());
        }
    }
}

#[cfg(test)]
fn verify_contact(state: &GameState, viewer: PlayerId, owner: PlayerId, plot: PlotId) {
    assert!(
        owner == viewer
            || !state
                .players()
                .get(owner)
                .is_some_and(|p| p.alive && p.human_difficulty.is_none())
            || state.diplomacy().has_met(viewer, owner),
        "missed contact on turn {}: {viewer:?} sees {owner:?} at {plot:?}",
        state.turn(),
    );
}

#[cfg(test)]
/// Cross-check both the cached path multiplicities and the published view.
pub(crate) fn verify_sight(world: crate::World<'_>, mask: BitMask64) {
    let rules = world.rules;
    let state = world.state;
    let runtime = world.runtime;
    let mut expected = BitSet::new(state.board().plot_count());
    let mut paths = vec![SightCount::default(); expected.len()];
    let mut detection = BitSet::new(expected.len());
    for i in mask.iter_ones() {
        let pid = PlayerId::from_index(i);
        let Some(player) = state.players().get(pid).filter(|p| p.alive) else {
            continue;
        };
        let _ = rebuild_paths(
            rules,
            state,
            player,
            &mut paths,
            &mut expected,
            &mut detection,
            &[],
            None,
        );
        let mut offsets = player.detection_offsets.clone();
        units::detection::refresh_offsets(&mut offsets, &mut paths, &mut detection);
        assert_eq!(
            offsets, player.detection_offsets,
            "unresolved detection deficit"
        );
        for &id in &player.units {
            if let Some(u) = state.units().get(id).filter(|u| u.plot.is_some()) {
                assert_eq!(
                    runtime.unit_sight[id.index()],
                    Some(units::geometry::restore(
                        rules,
                        state,
                        crate::state::UnitInstance::Unit(id),
                        units::Source::resolve(rules, state, u),
                        Vec::new()
                    )),
                    "unit sight source drifted for {id:?}"
                );
            }
        }
        assert_eq!(player.detection, detection, "detection drifted for {pid:?}");
        assert_eq!(
            runtime.sight_paths[i], paths,
            "sight counts drifted for {pid:?}"
        );
        assert_eq!(player.visible, expected, "visibility drifted for {pid:?}");
        for j in expected.iter_ones() {
            assert!(player.discovered.contains(j));
            let plot = PlotId::from_index(j);
            // UnitMoved also checks stationary observers, even without a sight gain.
            for id in state.units_at(plot) {
                if let Some(unit) = state.units().get(id) {
                    verify_contact(state, pid, unit.owner, plot);
                }
            }
            let mut report = snapshot_plot_for_player(rules, state, pid, plot);
            if player.surveyed_without_resources.contains(j) {
                report.resource = c6_core::ResourceKind::NONE;
            } else if player.kind == crate::state::PlayerKind::CityState
                && let Some(k) = state.board().resource(plot)
                && !player.sees_resource(rules.resource(k))
                && (player.remembered[j].resource == k || player.remembered[j].resource.is_none())
            {
                report.resource = player.remembered[j].resource;
            }
            assert_eq!(
                player.remembered[j], report,
                "memory drifted for {pid:?} on {j}"
            );
        }
    }
}

pub fn refresh_all(world: &mut WorldMut<'_>) {
    let mut mask = BitMask64::EMPTY;
    for (id, p) in world.state().players().iter() {
        if p.alive {
            mask.insert(id.index());
        }
    }
    refresh_player_mask(world, mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tile_sight_matches_distance_and_blockers_including_map_edges() {
        let sim = crate::Simulator::new_stock(crate::MatchConfig::default());
        let board = sim.state().board();
        let geometry = board.geometry();
        let mut actual = BitSet::new(board.plot_count());
        let mut expected = actual.clone();
        for i in 0..board.plot_count() {
            let origin = PlotId::from_index(i);
            actual.clear();
            expected.clear();
            visit_sight(board, origin, 2, |i, _| {
                actual.insert(i);
            });
            if rays::near_seam(geometry, origin, 2) {
                assert_eq!(actual, oracle::reference(board, origin, 2));
                continue;
            }
            expected.insert(i);
            for p in geometry
                .neighbors_raw(origin)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                expected.insert(p.index());
                {
                    let level = rays::level(board, p);
                    for n in geometry
                        .neighbors_raw(p)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                    {
                        if geometry.distance(origin, n) == 2
                            && (level
                                <= rays::elevation(board.terrain(origin), board.is_hills(origin))
                                || rays::level(board, n) > level)
                        {
                            expected.insert(n.index());
                        }
                    }
                }
            }
            assert_eq!(actual, expected, "sight from {origin:?}");
        }
    }
}
