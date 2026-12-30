//! XP2 outposts. Each tribe gets one activation after
//! shared research. The NPC driver chooses operations in c6-ai.
use crate::{GameEvent, SimRuntime};
use c6_core::{EntityId, PlayerId, PlotId, TribeId, UnitId};
use c6_rules::{
    CompiledRules, Domain, FormationClass, StockIds,
    barbarians::{RecruitTag, TribeKind, TribeName},
};
use c6_state::{Board, DeltaLog, GameState, WorldMut};

/// Only the two size thresholds are needed. The land area flood stops at
/// impassable tiles, while the water landmass includes ice.
pub(super) fn reaches_size<const N: usize>(
    b: &Board,
    start: PlotId,
    accepts: impl Fn(PlotId) -> bool,
) -> bool {
    let mut queue = [start; N];
    let mut count = 1;
    let mut head = 0;
    while head < count {
        let p = queue[head];
        head += 1;
        for n in b.geometry().neighbors_raw(p) {
            if n.is_some() && accepts(n) && !queue[..count].contains(&n) {
                queue[count] = n;
                count += 1;
                if count == N {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn classify(b: &Board, camp: PlotId, rules: &CompiledRules) -> TribeKind {
    if !reaches_size::<15>(b, camp, |p| b.is_passable_land(p)) {
        return TribeKind::Naval;
    }
    let mut water = b
        .geometry()
        .neighbors_raw(camp)
        .into_iter()
        .filter(|&p| p.is_some() && b.is_navigable_water(p));
    if water.clone().count() > 3
        && water.any(|p| reaches_size::<10>(b, p, |q| b.terrain(q).is_water()))
    {
        return TribeKind::Naval;
    }
    if b.geometry().in_radius(camp, 3).any(|(p, _)| {
        b.owner(p).is_none()
            && b.resource(p)
                .is_some_and(|resource| rules.resource(resource).key == "horses")
    }) {
        return TribeKind::Cavalry;
    }
    TribeKind::Melee
}

pub(super) fn name_tribe(w: &mut WorldMut<'_>, kind: TribeKind) -> Option<TribeName> {
    let clan = matches!(kind, TribeKind::Clan(_));
    let count = if clan { 6 } else { TribeName::NAMES_PER_KIND };
    // Unused names first. Once exhausted, retired names are sampled in
    // historical order, preserving repeated entries and excluding living names.
    let mut unused = (1u16 << count) - 1;
    let mut living = 0u16;
    let mut retired = 0u32;
    for tribe in w.state().tribes().iter().filter(|t| t.name.kind == kind) {
        let bit = 1 << (tribe.name.number - 1);
        unused &= !bit;
        if tribe.alive {
            living |= bit;
        }
    }
    let reusable =
        |t: &&c6_state::Tribe| t.name.kind == kind && living & (1 << (t.name.number - 1)) == 0;
    if unused == 0 {
        retired = w.state().tribes().iter().filter(reusable).count() as u32;
    }
    let number = if unused != 0 {
        let idx = w.gameplay_rng().below(unused.count_ones());
        for _ in 0..idx {
            unused &= unused - 1;
        }
        unused.trailing_zeros() as u8 + 1
    } else if retired > 0 {
        let idx = w.gameplay_rng().below(retired) as usize;
        w.state()
            .tribes()
            .iter()
            .filter(reusable)
            .nth(idx)
            .expect("counted retired name")
            .name
            .number
    } else {
        if clan {
            return None;
        }
        w.gameplay_rng().below(u32::from(count)) as u8 + 1
    };
    Some(TribeName { kind, number })
}

struct Activation<'a> {
    rules: &'a CompiledRules,
    state: &'a mut GameState,
    deltas: &'a mut DeltaLog,
    runtime: &'a mut SimRuntime,
    owner: PlayerId,
}

struct Recruiter<'a> {
    rules: &'a CompiledRules,
    state: &'a GameState,
    deltas: &'a DeltaLog,
    runtime: Option<&'a SimRuntime>,
    owner: PlayerId,
}

impl Recruiter<'_> {
    fn occupied(&self, plot: PlotId) -> bool {
        let units = self.state.units();
        let primary = |u: &c6_state::Unit| self.rules.unit(u.kind).on_primary_layer();
        match &self.runtime {
            Some(runtime) => runtime
                .units_at(plot)
                .any(|id| units.get(id).is_some_and(primary)),
            None => units.iter().any(|(_, u)| u.plot == plot && primary(u)),
        }
    }

    fn prepare(&self, tribe: TribeId, tag: RecruitTag, range: u16) -> Option<c6_state::Unit> {
        let unit = self.rules.unit(super::clans::live::best(
            self.rules, self.state, self.owner, tribe, tag,
        )?);
        let camp = self.state.tribes()[tribe.index()].camp;
        let board = self.state.board();
        // CreateUnits checks the primary layer and district before asking
        // Placement for a legal destination. A wonder is not a district.
        let mut recruit = super::super::fresh_unit(
            self.rules,
            self.state,
            self.owner,
            unit.kind,
            camp,
            Some(tribe),
        );
        recruit.plot = board
            .geometry()
            .neighborhood(camp, range)
            .find_map(|plot| {
                let passable = match unit.domain {
                    Domain::Sea => board.is_navigable_water(plot),
                    Domain::Land => board.is_passable_land(plot),
                    Domain::Air => false,
                };
                if !passable || board.district(plot).is_some() || self.occupied(plot) {
                    return None;
                }
                recruit.plot = plot;
                crate::movement::placement::recruit_location(
                    self.rules,
                    self.state,
                    self.deltas,
                    &recruit,
                )
            })?;
        Some(recruit)
    }
}

/// Changing the improvement owner removes and restores the outpost before
/// annexation disperses it. Even this short-lived tribe gets its initial
/// recruits, subject to the occupants left by its predecessor.
pub(super) fn transfer_camp(rules: &CompiledRules, world: &mut WorldMut<'_>, plot: PlotId) {
    if world.state().clan_claim_counter().is_some()
        || !world
            .state()
            .camps()
            .iter()
            .any(|c| c.plot == plot && c.tribe.is_some())
    {
        return;
    }
    let Some(owner) = world
        .state()
        .players()
        .iter()
        .find_map(|(id, p)| (p.kind == c6_state::PlayerKind::Barbarian).then_some(id))
    else {
        return;
    };
    world.remove_camp(rules, plot);
    world.place_camp(plot, world.state().turn());
    let kind = classify(world.state().board(), plot, rules);
    let name = name_tribe(world, kind).unwrap();
    let id = world.start_tribe(plot, name).unwrap();
    let mut spawn = |tag, range| {
        let recruit = Recruiter {
            rules,
            state: world.state(),
            deltas: world.pending_changes(),
            runtime: None,
            owner,
        }
        .prepare(id, tag, range)?;
        Some(world.spawn_placed(rules, recruit))
    };
    spawn(RecruitTag::AntiCavalry, 0);
    if let Some(scout) = spawn(kind.scout(), 3) {
        world.edit_tribe(id, |t| t.scout = scout);
    }
}

impl Activation<'_> {
    fn spawn(&mut self, tribe: TribeId, tag: RecruitTag, range: u16) -> Option<UnitId> {
        let mut recruit = Recruiter {
            rules: self.rules,
            state: self.state,
            deltas: self.deltas,
            runtime: Some(self.runtime),
            owner: self.owner,
        }
        .prepare(tribe, tag, range)?;
        // AI Control::OnUnitCreated marks new units processed and finishes moves
        // during their owner's active turn. Recruitment skips processed units.
        recruit.acted_this_turn = true;
        recruit.movement = c6_core::MovementPoints::ZERO;
        let id = self
            .state
            .world_mut(self.deltas)
            .spawn_placed(self.rules, recruit);
        // A second recruit in this activation must see this occupant.
        self.runtime
            .sync_spatial(self.rules, self.state, self.deltas);
        Some(id)
    }

    fn defender(&mut self, id: TribeId) -> Option<UnitId> {
        let tag = match self.state.tribes()[id.index()].name.kind {
            TribeKind::Clan(k) => k.roles()[2]?,
            _ => RecruitTag::AntiCavalry,
        };
        self.spawn(id, tag, 0)
    }

    fn initialize(&mut self, plot: PlotId, ids: StockIds) {
        let mut w = self.state.world_mut(self.deltas);
        let name = if w.state().clan_claim_counter().is_some() {
            let Some(name) = super::clans::live::choose_name(self.rules, ids, &mut w, plot) else {
                w.remove_camp(self.rules, plot);
                return;
            };
            name
        } else {
            let kind = classify(w.state().board(), plot, self.rules);
            name_tribe(&mut w, kind).unwrap()
        };
        let kind = name.kind;
        let Some(id) = w.start_tribe(plot, name) else {
            return;
        };
        super::clans::refresh_conversion(self.rules, &mut w);
        let defender = self.defender(id);
        let scout = self.spawn(id, kind.scout(), 3);
        self.state.world_mut(self.deltas).edit_tribe(id, |t| {
            t.defender = defender.unwrap_or(UnitId::NONE);
            t.scout = scout.unwrap_or(UnitId::NONE);
        });
    }

    fn advance(&mut self, id: TribeId) {
        let tribe = &self.state.tribes()[id.index()];
        let mut military_turns = tribe.military_turns + 1;
        let mut military_count = tribe.military_count;
        let mut needed = tribe.needed;
        let mut scout = tribe.scout;
        let mut scout_turns = tribe.scout_turns;
        let name = tribe.name;
        let (interval, tags) = tribe.recruitment(self.state.game_speed());
        if military_turns >= interval {
            military_turns = 0;
            if let Some(slot) = needed.iter().position(|&count| count != 0) {
                // A requested tag is consumed even on a blocked camp. These
                // spawns do not increment the standard reinforcement counter.
                self.spawn(id, tags[slot], 1);
                needed[slot] -= 1;
            } else if military_count < 5 {
                let ranged = self.state.world_mut(self.deltas).gameplay_rng().below(100)
                    < name.ranged_percent();
                if self.spawn(id, name.kind.military(ranged), 1).is_some() {
                    military_count += 1;
                }
            }
        } else if scout.is_none() {
            scout_turns += 1;
            if scout_turns > 4 {
                scout_turns = 0;
                scout = self.spawn(id, name.kind.scout(), 2).unwrap_or(UnitId::NONE);
            }
        }
        let mut w = self.state.world_mut(self.deltas);
        w.edit_tribe(id, |t| {
            t.boldness += 2;
            t.needed = needed;
            t.scout = scout;
            t.scout_turns = scout_turns;
            t.military_count = military_count;
            t.military_turns = military_turns;
        });
        super::raids::activate_queue(&mut w, id);
    }
}

/// A notice discloses the camp alone. Never take a fresh terrain snapshot
/// from a plot that the recipient cannot currently see.
fn announce(world: &mut WorldMut<'_>, plot: PlotId, events: &mut Vec<GameEvent>) {
    for index in 0..world.state().players().slot_count() {
        let player = PlayerId::from_index(index);
        let Some(p) = world.state().players().get(player) else {
            continue;
        };
        if !p.alive || p.kind != c6_state::PlayerKind::Major || !p.discovered.contains(plot.index())
        {
            continue;
        }
        let mut memory = p.remembered[plot.index()];
        memory.navigation |= c6_state::RememberedPlot::BARBARIAN_CAMP;
        world.remember_plot(player, plot, memory);
        events.push(GameEvent::NewBarbarianCamp { player, plot });
    }
}

pub(crate) fn activate(
    rules: &CompiledRules,
    ids: StockIds,
    state: &mut GameState,
    deltas: &mut DeltaLog,
    runtime: &mut SimRuntime,
    owner: PlayerId,
    events: &mut Vec<GameEvent>,
) {
    runtime.sync_spatial(rules, state, deltas);
    let mut turn = Activation {
        rules,
        state,
        deltas,
        runtime,
        owner,
    };
    let mut i = 0;
    while i < turn.state.camps().len() {
        let camp = turn.state.camps()[i];
        if camp.tribe.is_none() {
            turn.initialize(camp.plot, ids);
            if !turn.state.board().has_camp(camp.plot) {
                continue;
            }
        }
        i += 1;
    }
    if turn.state.board().camp_regions().is_empty() {
        super::super::regions::assign(&mut turn.state.world_mut(turn.deltas), Vec::new());
    }
    let mut map = turn.runtime.camp_map.take().unwrap_or_default();
    let draws = map.evaluate(turn.state);
    for _ in 0..draws {
        let mut w = turn.state.world_mut(turn.deltas);
        let Some(plot) = map.draw(w.gameplay_rng()) else {
            break;
        };
        if draws > 1
            && w.state().tribes().iter().any(|t| {
                w.state().board().geometry().distance(plot, t.camp) <= super::placement::SPACING
            })
        {
            continue;
        }
        w.place_camp(plot, w.state().turn());
        turn.initialize(plot, ids);
        if !turn.state.board().has_camp(plot) {
            continue;
        }
        announce(&mut turn.state.world_mut(turn.deltas), plot, events);
    }
    turn.runtime.camp_map = Some(map);
    for i in 0..turn.state.camps().len() {
        if let Some(id) = turn.state.camps()[i].tribe {
            super::clans::advance(rules, &mut turn.state.world_mut(turn.deltas), owner, id);
            turn.advance(id);
        }
    }
    if !turn.state.clan_seats().is_empty() {
        super::clans::convert(rules, ids, &mut turn.state.world_mut(turn.deltas), owner);
    }
    super::clans::live::claims(rules, &mut turn.state.world_mut(turn.deltas), owner);
}

/// Manager::OnCombatOccurred requires two units. Noncombat removals and
/// district fire do not dispatch this tribe callback.
pub(crate) fn combat_loss(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    winner: UnitId,
    loser: UnitId,
) {
    let Some(lost) = world.state().units().get(loser) else {
        return;
    };
    if let Some(id) = lost.tribe {
        let support = rules.unit(lost.kind).formation == FormationClass::Support;
        world.edit_tribe(id, |t| {
            if t.scout == loser {
                t.report = None;
                t.scout = UnitId::NONE;
                t.scout_turns = 0;
                t.boldness -= 5;
            } else {
                if !support {
                    t.military_count -= 1;
                }
                if t.defender == loser {
                    t.defender = UnitId::NONE;
                }
                t.boldness -= 10;
            }
        });
    } else if let Some(id) = world.state().units().get(winner).and_then(|u| u.tribe) {
        world.edit_tribe(id, |t| t.boldness += 15);
    }
}

/// ClansManager::OnGameTurnEnded. Only occupied camps retaliate.
pub(crate) fn reprisals(
    rules: &CompiledRules,
    state: &mut GameState,
    deltas: &mut DeltaLog,
    runtime: &mut SimRuntime,
) {
    if state.clan_claim_counter().is_none() {
        return;
    }
    let Some(owner) = state
        .players()
        .iter()
        .find_map(|(id, p)| (p.kind == c6_state::PlayerKind::Barbarian).then_some(id))
    else {
        return;
    };
    let mut a = Activation {
        rules,
        state,
        deltas,
        runtime,
        owner,
    };
    for i in 0..a.state.tribes().len() {
        let t = &a.state.tribes()[i];
        if !t.alive || t.clan_raids.last().map(|x| x.1) != Some(a.state.turn()) {
            continue;
        }
        let id = TribeId::from_index(i);
        let camp = t.camp;
        a.runtime.sync_spatial(a.rules, a.state, a.deltas);
        if a.runtime.units_at(camp).next().is_none() {
            continue;
        }
        let mut foreign: Vec<_> = a
            .runtime
            .units_at(camp)
            .filter_map(|unit| {
                let u = a.state.units().get(unit)?;
                (u.owner != owner || u.tribe != Some(id))
                    .then_some((a.state.arrival_order(unit), unit))
            })
            .collect();
        foreign.sort_unstable();
        for (_, unit) in foreign {
            crate::movement::placement::expel_from_camp(
                rules,
                &mut a.state.world_mut(a.deltas),
                unit,
            );
        }
        a.runtime.sync_spatial(a.rules, a.state, a.deltas);
        if let Some(defender) = a.defender(id) {
            a.state
                .world_mut(a.deltas)
                .edit_tribe(id, |t| t.defender = defender);
        }
    }
}
