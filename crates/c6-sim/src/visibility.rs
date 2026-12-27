//! Zero-allocation BitSet sight calculation, fog-of-war updates, and first-contact discovery.

mod forecast;
#[cfg(test)]
mod oracle;
mod rays;
pub use forecast::projected_sight;
pub(crate) mod units;
use crate::progression::ages::exploration::Discoveries;
use crate::runtime::SimRuntime;
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId};
use c6_rules::CompiledRules;
use c6_state::{Board, Delta, GameState, Player, RememberedPlot, WorldMut};

/// Computes visible tiles from a single observer plot with `sight` radius,
/// honoring Civ VI hill elevation and Woods/Rainforest/Mountain line-of-sight blocking.
/// Stock radii use only stack storage and precomputed inward rays.
fn visit_sight(
    board: &Board,
    origin: PlotId,
    sight: u32,
    elevated: bool,
    visit: impl FnMut(usize, bool),
) {
    visit_levels(
        board,
        origin,
        sight,
        elevated,
        |p| rays::level(board, p),
        visit,
    )
}

fn visit_levels(
    board: &Board,
    origin: PlotId,
    sight: u32,
    elevated: bool,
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
    if sight == 2 {
        for (dir, p) in ring1.into_iter().enumerate() {
            if p.is_none() {
                continue;
            }
            let level = height_at(p);
            let next = geom.neighbors_raw(p);
            for n in [next[(dir + 5) % 6], next[dir], next[(dir + 1) % 6]] {
                if n.is_some() && (level <= elevated as u8 || height_at(n) > level) {
                    visit(n.index(), false);
                }
            }
        }
        return;
    }
    rays::visit(board, origin, sight, elevated as u8, height_at, &mut |i| {
        visit(i, false)
    });
}

#[inline]
fn elevated(
    rules: &CompiledRules,
    board: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
    p: PlotId,
) -> bool {
    board.is_hills(p)
        || board
            .district(p)
            .and_then(|id| districts.get(id))
            .is_some_and(|d| d.completed && rules.district(d.kind).defensible)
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

/// XP2 first contact changes visibility count by zero. Update only new
/// discoveries, including recipients of this player's direct shared sight.
pub(crate) fn reveal_capital(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    center: PlotId,
) {
    let mut targets = shares_with(rules, world.state(), actor);
    targets.insert(actor.index());
    for i in targets.iter_ones() {
        let pid = PlayerId::from_index(i);
        let mut discoveries = Discoveries::start(world.state(), pid);
        let mut changed = false;
        world.update_player_sight(pid, |p, b, districts| {
            for plot in b.geometry().neighborhood(center, 1) {
                let i = plot.index();
                if p.discovered.contains(i) {
                    continue;
                }
                if let Some(found) = &mut discoveries {
                    found.visit(p.discovered, b, i, false);
                }
                p.discovered.insert(i);
                p.remembered[i] = snapshot(rules, b, districts, Some(p.resources), plot);
                changed = true;
            }
        });
        if changed {
            if let Some(found) = discoveries {
                found.finish(rules, world, pid);
            }
            world.mark_map_surveyed(pid);
        }
    }
}

/// Orbit reveals the terrain once. It does not keep foreign units visible.
pub(crate) fn survey_world(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let mut discoveries = Discoveries::start(world.state(), actor);
    world.update_player_sight(actor, |p, board, districts| {
        for i in 0..board.plot_count() {
            if let Some(found) = &mut discoveries {
                found.visit(p.discovered, board, i, false);
            }
            p.discovered.insert(i);
            p.remembered[i] = snapshot(
                rules,
                board,
                districts,
                Some(p.resources),
                PlotId::from_index(i),
            );
        }
    });
    if let Some(found) = discoveries {
        found.finish(rules, world, actor);
    }
    world.mark_map_surveyed(actor);
}

#[inline]
fn snapshot(
    rules: &CompiledRules,
    b: &Board,
    districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
    p: Option<c6_state::entities::ResourceVisibility>,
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
        wonder: b.wonder(plot).unwrap_or(c6_core::WonderKind::NONE),
    }
}

pub(crate) fn through_features(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
) -> bool {
    crate::modifiers::has_ability(rules, state, u, c6_rules::RuleFlag::SeeThroughFeatures)
}

fn unit_sight(
    board: &Board,
    origin: PlotId,
    sight: u32,
    elevated: bool,
    through: bool,
    source: &c6_rules::UnitDef,
    mut visit: impl FnMut(usize, bool),
) {
    visit_levels(
        board,
        origin,
        sight,
        elevated,
        |p| {
            rays::height(
                board.terrain(p),
                board.is_hills(p),
                board.feature(p),
                board.landmark(p),
                through,
            )
        },
        |i, near| {
            // XP2 Unit::Sight::Manager uses the source's native domain and
            // the target tile's terrain. Ring zero and one reveal all types.
            let detected = near
                || source.flags.detects_concealed
                    && match source.domain {
                        c6_rules::Domain::Land => !board.terrain(PlotId::from_index(i)).is_water(),
                        c6_rules::Domain::Sea => board.terrain(PlotId::from_index(i)).is_water(),
                        c6_rules::Domain::Air => false,
                    };
            visit(i, detected);
        },
    )
}

/// Dispatch discoveries in sight order. Only the scout that made the
/// plot visible can report it. A map rebuild must never replay sightings.
pub(crate) fn scout_discoveries(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    unit: c6_core::UnitId,
) {
    let s = world.state();
    let Some(u) = s.units().get(unit) else {
        return;
    };
    let Some(id) = u.tribe else {
        return;
    };
    if !s
        .tribes()
        .get(id.index())
        .is_some_and(|t| t.alive && t.scout == unit)
    {
        return;
    }
    let Some(observer) = s.players().get(u.owner) else {
        return;
    };
    let b = s.board();
    let origin = u.plot;
    let range = sight_range(rules, s, u);
    if range == 0 {
        return;
    }
    let mut sightings = crate::world::barbarians::raids::Sightings::default();
    let mut reveal = |i: usize| {
        if !observer.visible.contains(i) {
            sightings.observe(s, id, PlotId::from_index(i));
        }
    };
    reveal(origin.index());
    for p in b.geometry().neighbors_raw(origin) {
        if p.is_some() {
            reveal(p.index());
        }
    }
    if range > 1 {
        let through = through_features(rules, s, u);
        rays::scan::<true>(
            b,
            origin,
            range,
            elevated(rules, b, s.districts(), origin) as u8,
            |p| {
                rays::height(
                    b.terrain(p),
                    b.is_hills(p),
                    b.feature(p),
                    b.landmark(p),
                    through,
                )
            },
            &mut reveal,
        );
    }
    sightings.apply(world, id);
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
        elevated(r, b, s.districts(), origin)
    } else {
        let m = observer.remembered[i];
        m.hills
            || (m.district_kind.is_some()
                && m.navigation & RememberedPlot::DISTRICT_ACTIVE != 0
                && r.district(m.district_kind).defensible)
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
    unit: Option<&c6_state::Unit>,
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

pub fn sight_range(rules: &CompiledRules, state: &GameState, unit: &c6_state::Unit) -> u32 {
    let extra = crate::modifiers::unit_bonus(rules, state, unit, c6_rules::Channel::SightRange);
    (rules.unit(unit.kind).sight as i32 + extra).max(0) as u32
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct SightCount {
    visible: u32,
    detected: u32,
}

/// Detection is an additional layer of sight, not a global visibility grant.
#[inline]
pub fn sees_unit(r: &CompiledRules, s: &GameState, p: &Player, u: &c6_state::Unit) -> bool {
    let i = u.plot.index();
    if !p.visible.contains(i) {
        return false;
    }
    if p.id == u.owner || p.detection.contains(i) {
        return true;
    }
    let concealed = r.unit(u.kind).flags.concealed
        || crate::modifiers::has_ability(r, s, u, c6_rules::RuleFlag::Concealed);
    !concealed
        || (p.detection.is_empty()
            && p.units
                .iter()
                .filter_map(|&id| s.units().get(id))
                .any(|d| s.board().geometry().distance(d.plot, u.plot) <= 1))
}

fn allied_sight(rules: &CompiledRules, state: &GameState, a: PlayerId, b: PlayerId) -> bool {
    let rel = state.diplomacy().get(a, b);
    rel.permanent_alliance
        || rel.shared_emergency
        || rel.alliance
            && ((rel.alliance_kind == Some(c6_rules::Alliance::Military)
                && rel.alliance_level(state.game_speed()) >= 2)
                || [a, b].into_iter().any(|id| {
                    crate::modifiers::has_flag(
                        rules,
                        state,
                        c6_rules::RuleFlag::ShareAllianceSight,
                        &crate::modifiers::EvalContext::for_player(id),
                    )
                }))
}

/// A patrol's base may be in fog while its deployed tile is visible, or vice versa.
pub fn observed_units<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    player: &'a Player,
) -> impl Iterator<Item = (&'a c6_state::Unit, PlotId)> + 'a {
    let stationed = runtime
        .visible_units(&player.visible)
        .filter_map(move |id| {
            let u = state.units().get(id)?;
            if rules.unit(u.kind).domain == c6_rules::Domain::Air
                && state.flight(id).is_some_and(|f| f.patrol.is_some())
            {
                return None;
            }
            sees_unit(rules, state, player, u).then_some((u, u.plot))
        });
    stationed.chain(state.flights().iter().filter_map(move |f| {
        let plot = f.patrol?;
        if !player.visible.contains(plot.index()) {
            return None;
        }
        Some((state.units().get(f.unit)?, plot))
    }))
}

fn shares_with(rules: &CompiledRules, state: &GameState, owner: PlayerId) -> BitMask64 {
    let mut recipients = BitMask64::EMPTY;
    // Permanent teams and hostile emergencies have no associated deal.
    // Incremental sight must use the same direct recipients as a rebuild.
    for (ally, p) in state.players().iter() {
        if ally != owner
            && p.alive
            && p.kind == c6_state::PlayerKind::Major
            && allied_sight(rules, state, owner, ally)
        {
            recipients.insert(ally.index());
        }
    }
    if state
        .players()
        .get(owner)
        .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
        && let Some(major) = state.suzerain(owner)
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
    sources: Option<&mut [Option<units::Source>]>,
) -> Option<Discoveries> {
    let mut discoveries = sources
        .as_ref()
        .and_then(|_| Discoveries::start(state, player.id));
    paths.fill(SightCount::default());
    visible.clear();
    detection.clear();
    let mut add = |i: usize, detect: bool, unit: Option<c6_core::UnitId>| {
        if let (Some(found), Some(id)) = (&mut discoveries, unit)
            && paths[i].visible == 0
            && !player.discovered.contains(i)
            && let Some(k) = state.board().natural_wonder(PlotId::from_index(i))
        {
            found.witness(k, id);
        }
        paths[i].visible += 1;
        visible.insert(i);
        if detect {
            paths[i].detected += 1;
            detection.insert(i);
        }
    };
    // Share direct sources only. A friend's allies cannot relay their sight.
    add_sources(rules, state, player, sources, &mut add);
    if player.kind == c6_state::PlayerKind::Major {
        for (id, source) in state.players().iter() {
            if !source.alive || id == player.id {
                continue;
            }
            if allied_sight(rules, state, player.id, id)
                || (source.kind == c6_state::PlayerKind::CityState
                    && state.effective_envoys(player.id, id) >= 3
                    && state.suzerain(id) == Some(player.id))
            {
                add_sources(rules, state, source, None, &mut add);
            }
        }
    }
    discoveries
}

fn add_sources(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    mut sources: Option<&mut [Option<units::Source>]>,
    mut add: impl FnMut(usize, bool, Option<c6_core::UnitId>),
) {
    for &id in &player.units {
        if let Some(u) = state.units().get(id) {
            let source = units::Source::resolve(rules, state, u);
            if let Some(index) = &mut sources {
                index[id.index()] = Some(source);
            }
            // Only the direct observer earns experience. Shared vision still
            // counts toward exploration, regardless of the unit's owner.
            let unit = sources.is_some().then_some(id);
            source.visit(rules, state.board(), state.districts(), |i, detect| {
                add(i, detect, unit)
            });
        }
    }
    let mut add = |i, detect| add(i, detect, None);
    for flight in state.flights() {
        if let Some(plot) = flight.patrol
            && state
                .units()
                .get(flight.unit)
                .is_some_and(|u| u.owner == player.id)
        {
            visit_sight(
                state.board(),
                plot,
                2,
                elevated(rules, state.board(), state.districts(), plot),
                &mut add,
            );
        }
    }
    for station in player
        .espionage
        .spies
        .iter()
        .flatten()
        .filter_map(|spy| spy.station)
    {
        if station
            .assignment
            .is_some_and(|job| job.mission == c6_state::espionage::Mission::Travel)
        {
            continue;
        }
        if let Some(city) = state
            .cities()
            .get(station.city)
            .filter(|c| c.owner == station.owner)
        {
            visit_sight(
                state.board(),
                city.plot,
                2,
                elevated(rules, state.board(), state.districts(), city.plot),
                &mut add,
            );
        }
    }
    for &plot in state.board().outside_improvements() {
        if state.board().improvement_owner(plot) == Some(player.id) {
            visit_sight(state.board(), plot, 1, false, |i, _| add(i, false));
        }
    }
    for &id in &player.cities {
        if let Some(city) = state.cities().get(id) {
            for &plot in &city.territory {
                visit_sight(state.board(), plot, 1, false, |i, _| add(i, false));
            }
        }
    }
}

// Check only unmet empires. A stationary observer can also discover a
// foreign unit that has entered a plot already in sight.
fn detect_contacts(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId) {
    let state = world.state();
    let mut known = state.diplomacy().met_mask(pid);
    known.insert(pid.index());
    if known.count() as usize == state.players().slot_count() {
        return;
    }
    let observer = state.players().get(pid).unwrap();
    let visible = &observer.visible;
    let mut contacts = BitMask64::EMPTY;
    for (owner, other) in state.players().iter() {
        if known.contains(owner.index()) {
            continue;
        }
        // Contact is bilateral even when the stationary observer has
        // greater range. Its own sight counts need no recomputation.
        let seen_by_other = other.alive
            && state
                .players()
                .get(pid)
                .unwrap()
                .units
                .iter()
                .filter_map(|&id| state.units().get(id))
                .any(|u| sees_unit(rules, state, other, u));
        if seen_by_other
            || other.units.iter().any(|&id| {
                state
                    .units()
                    .get(id)
                    .is_some_and(|u| sees_unit(rules, state, observer, u))
            })
            || other
                .cities
                .iter()
                .filter_map(|&id| state.cities().get(id))
                .flat_map(|city| &city.territory)
                .any(|&plot| {
                    visible.contains(plot.index()) && state.board().owner(plot) == Some(owner)
                })
        {
            contacts.insert(owner.index());
        }
    }
    for idx in contacts.iter_ones() {
        crate::progression::boosts::met(rules, world, pid, PlayerId::from_index(idx));
    }
}

/// Visibility itself is unchanged for these players. Preserve the old
/// snapshot under fog, and apply each observer's resource reveal rules.
pub(crate) fn refresh_memory(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    observers: BitMask64,
    plots: &[PlotId],
) {
    for i in observers.iter_ones() {
        let player = PlayerId::from_index(i);
        world.update_player_sight(player, |p, b, districts| {
            for &plot in plots {
                if p.visible.contains(plot.index()) {
                    p.remembered[plot.index()] =
                        snapshot(rules, b, districts, Some(p.resources), plot);
                }
            }
        });
        detect_contacts(rules, world, player);
    }
}

/// Full refresh for structural changes and fresh runtimes.
pub fn refresh_player_mask(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut SimRuntime,
    player_mask: BitMask64,
) {
    refresh_changed(rules, world, runtime, player_mask, player_mask);
}

/// Rebuild the affected footprints. Warm observers with unchanged reveal
/// techs only need snapshots of new sight and edited, still-visible plots.
pub(crate) fn refresh_changed(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut SimRuntime,
    player_mask: BitMask64,
    rescan: BitMask64,
) {
    let state = world.state();
    let plots = state.board().plot_count();
    runtime.unit_sight.resize(state.units().slot_count(), None);
    runtime
        .sight_paths
        .resize_with(state.players().slot_count(), Vec::new);
    for idx in player_mask.iter_ones() {
        let pid = PlayerId::from_index(idx);
        let Some(player) = world.state().players().get(pid).filter(|p| p.alive) else {
            continue;
        };
        let paths = &mut runtime.sight_paths[idx];
        let all = paths.len() != plots || rescan.contains(idx);
        paths.resize(plots, SightCount::default());
        let visible = &mut runtime.scratch.sight_buf;
        let detection = &mut runtime.scratch.detection_buf;
        let mut discoveries = rebuild_paths(
            rules,
            world.state(),
            player,
            paths,
            visible,
            detection,
            Some(&mut runtime.unit_sight),
        );
        world.update_player_sight(pid, |p, b, districts| {
            if p.detection.len() != plots {
                *p.detection = BitSet::new(plots);
            }
            p.detection.clear();
            p.detection.union_with(detection);
            if let Some(found) = &mut discoveries {
                for i in visible.difference(p.visible) {
                    found.visit(p.discovered, b, i, true);
                }
            }
            p.discovered.union_with(visible);
            if all {
                p.visible.clear();
            }
            for i in visible.difference(p.visible) {
                let plot = PlotId::from_index(i);
                let memory = snapshot(rules, b, districts, Some(p.resources), plot);
                if p.remembered[i] != memory {
                    runtime.terrain.changed(pid, plot);
                    p.remembered[i] = memory;
                }
            }
            if !all {
                for &plot in &runtime.scratch.seen_changes {
                    if visible.contains(plot.index()) && p.visible.contains(plot.index()) {
                        p.remembered[plot.index()] =
                            snapshot(rules, b, districts, Some(p.resources), plot);
                    }
                }
            }
            p.visible.clear();
            p.visible.union_with(visible);
        });
        if let Some(found) = discoveries {
            found.finish(rules, world, pid);
        }
    }
    for i in player_mask.iter_ones() {
        let pid = PlayerId::from_index(i);
        if world.state().players().get(pid).is_some_and(|p| p.alive) {
            detect_contacts(rules, world, pid);
        }
    }
}

/// Cross-check both the cached path multiplicities and the published view.
pub(crate) fn verify_sight(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    mask: BitMask64,
) {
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
            None,
        );
        for &id in &player.units {
            if let Some(u) = state.units().get(id) {
                assert_eq!(
                    runtime.unit_sight[id.index()],
                    Some(units::Source::resolve(rules, state, u)),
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
            for owner in
                state
                    .board()
                    .owner(plot)
                    .into_iter()
                    .chain(runtime.units_at(plot).filter_map(|id| {
                        state
                            .units()
                            .get(id)
                            .filter(|u| sees_unit(rules, state, player, u))
                            .map(|u| u.owner)
                    }))
            {
                assert!(
                    owner == pid || state.diplomacy().has_met(pid, owner),
                    "missed contact"
                );
            }
            assert_eq!(
                player.remembered[j],
                snapshot_plot_for_player(rules, state, pid, PlotId::from_index(j)),
                "memory drifted for {pid:?} on {j}"
            );
        }
    }
}

pub fn refresh_all(rules: &CompiledRules, world: &mut WorldMut<'_>, runtime: &mut SimRuntime) {
    let mut mask = BitMask64::EMPTY;
    for (id, p) in world.state().players().iter() {
        if p.alive {
            mask.insert(id.index());
        }
    }
    refresh_player_mask(rules, world, runtime, mask);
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
            visit_sight(board, origin, 2, board.is_hills(origin), |i, _| {
                actual.insert(i);
            });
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
                            && (level <= board.is_hills(origin) as u8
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
