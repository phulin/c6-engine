//! XP2 outposts. Each tribe gets one activation after
//! shared research. The NPC driver chooses operations in c6-ai.
use crate::WorldMut;
use crate::state::Board;
use c6_core::{EntityId, PlayerId, PlotId, TribeId, UnitId};
use c6_rules::{
    CompiledRules, Domain, FormationClass,
    barbarians::{RecruitTag, TribeKind, TribeName},
};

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

pub fn ocean_coast(b: &Board, plot: PlotId) -> bool {
    b.geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .any(|p| b.is_navigable_water(p) && reaches_size::<10>(b, p, |q| b.terrain(q).is_water()))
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
        |t: &&crate::state::Tribe| t.name.kind == kind && living & (1 << (t.name.number - 1)) == 0;
    if unused == 0 {
        retired = w.state().tribes().iter().filter(reusable).count() as u32;
    }
    let number = if unused != 0 {
        let idx = w.draw_gameplay(unused.count_ones());
        for _ in 0..idx {
            unused &= unused - 1;
        }
        unused.trailing_zeros() as u8 + 1
    } else if retired > 0 {
        let idx = w.draw_gameplay(retired) as usize;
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
        w.draw_gameplay(u32::from(count)) as u8 + 1
    };
    Some(TribeName { kind, number })
}

struct Activation<'a, 's> {
    world: &'a mut WorldMut<'s>,
    owner: PlayerId,
}

fn recruit(
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    tribe: TribeId,
    tag: RecruitTag,
    range: u16,
    scout: bool,
    active: bool,
) -> Option<UnitId> {
    let rules = world.rules();
    let state = world.state();
    let kind = super::clans::live::best(state, owner, tribe, tag)?;
    let water = rules.unit(kind).domain == Domain::Sea;
    let camp = state.tribes()[tribe.index()].camp;
    let geometry = state.board().geometry().clone();
    for plot in geometry.neighborhood(camp, range) {
        let s = world.state();
        let b = s.board();
        if b.is_impassable(plot)
            || b.terrain(plot).is_water() != water
            || b.has_structure(plot)
            || s.units_at(plot)
                .any(|id| rules.unit(world.unit(id).kind).on_primary_layer())
        {
            continue;
        }
        let mut unit = super::super::fresh_unit(s, owner, kind, plot, Some(tribe));
        if active {
            unit.acted_this_turn = true;
            unit.movement = c6_core::MovementPoints::ZERO;
        }
        unit.id = world.spawn_unplaced(unit);
        if let Some(to) = crate::movement::placement::recruit_location(world.state(), &unit) {
            world.place_recruit(unit.id, to, scout);
            return Some(unit.id);
        }
        world.delay_unit_death(unit.id);
    }
    None
}

/// Changing the improvement owner removes and restores the outpost before
/// annexation disperses it. Even this short-lived tribe gets its initial
/// recruits, subject to the occupants left by its predecessor.
pub(super) fn transfer_camp(world: &mut WorldMut<'_>, plot: PlotId) {
    let rules = world.rules();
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
        .find_map(|(id, p)| (p.kind == crate::state::PlayerKind::Barbarian).then_some(id))
    else {
        return;
    };
    world.remove_camp(plot);
    world.place_camp(plot, world.state().turn());
    let kind = classify(world.state().board(), plot, rules);
    let name = name_tribe(world, kind).unwrap();
    let id = world.start_tribe(plot, name).unwrap();
    recruit(world, owner, id, RecruitTag::AntiCavalry, 0, false, false);
    if let Some(scout) = recruit(world, owner, id, kind.scout(), 3, true, false) {
        world.set_tribe_scout(id, scout);
    }
}

impl Activation<'_, '_> {
    fn spawn(
        &mut self,
        tribe: TribeId,
        tag: RecruitTag,
        range: u16,
        scout: bool,
    ) -> Option<UnitId> {
        recruit(self.world, self.owner, tribe, tag, range, scout, true)
    }

    fn defender(&mut self, id: TribeId) -> Option<UnitId> {
        let tag = match self.world.state().tribes()[id.index()].name.kind {
            TribeKind::Clan(k) => k.roles()[2]?,
            _ => RecruitTag::AntiCavalry,
        };
        self.spawn(id, tag, 0, false)
    }

    fn initialize(&mut self, plot: PlotId) {
        let w = &mut *self.world;
        let name = if w.state().clan_claim_counter().is_some() {
            let Some(name) = super::clans::live::choose_name(w, plot) else {
                w.remove_camp(plot);
                return;
            };
            name
        } else {
            let kind = classify(w.state().board(), plot, w.rules());
            name_tribe(w, kind).unwrap()
        };
        let kind = name.kind;
        let Some(id) = w.start_tribe(plot, name) else {
            return;
        };
        super::clans::refresh_conversion(w);
        let defender = self.defender(id);
        let scout = self.spawn(id, kind.scout(), 3, true);
        self.world
            .set_tribe_defender(id, defender.unwrap_or(UnitId::NONE));
        self.world
            .set_tribe_scout(id, scout.unwrap_or(UnitId::NONE));
    }

    fn advance(&mut self, id: TribeId) {
        let tribe = &self.world.state().tribes()[id.index()];
        let mut military_turns = tribe.military_turns + 1;
        let mut military_count = tribe.military_count;
        let mut needed = tribe.needed;
        let mut scout = tribe.scout;
        let mut scout_turns = tribe.scout_turns;
        let name = tribe.name;
        let (interval, tags) = tribe.recruitment(self.world.state().game_speed());
        if military_turns >= interval {
            military_turns = 0;
            if let Some(slot) = needed.iter().position(|&count| count != 0) {
                // A requested tag is consumed even on a blocked camp. These
                // spawns do not increment the standard reinforcement counter.
                self.spawn(id, tags[slot], 1, false);
                needed[slot] -= 1;
            } else if military_count < 5 {
                let ranged = self.world.draw_gameplay(100) < name.ranged_percent();
                if self
                    .spawn(id, name.kind.military(ranged), 1, false)
                    .is_some()
                {
                    military_count += 1;
                }
            }
        } else if scout.is_none() {
            scout_turns += 1;
            if scout_turns > 4 {
                scout_turns = 0;
                scout = self
                    .spawn(id, name.kind.scout(), 2, true)
                    .unwrap_or(UnitId::NONE);
            }
        }
        let w = &mut *self.world;
        w.set_tribe_recruitment_state(
            id,
            needed,
            scout,
            scout_turns,
            military_count,
            military_turns,
            2,
        );
        super::raids::activate_queue(w, id);
    }
}

/// A notice discloses the camp alone. Never take a fresh terrain snapshot
/// from a plot that the recipient cannot currently see.
fn announce(world: &mut WorldMut<'_>, plot: PlotId) {
    for index in 0..world.state().players().slot_count() {
        let player = PlayerId::from_index(index);
        let Some(p) = world.state().players().get(player) else {
            continue;
        };
        if !p.alive
            || p.kind != crate::state::PlayerKind::Major
            || !p.discovered.contains(plot.index())
        {
            continue;
        }
        let mut memory = p.remembered[plot.index()];
        memory.navigation |= crate::state::RememberedPlot::BARBARIAN_CAMP;
        world.remember_plot(player, plot, memory);
    }
}

pub(crate) fn activate(world: &mut WorldMut, owner: PlayerId) {
    let mut turn = Activation { world, owner };
    let mut i = 0;
    while i < turn.world.state().camps().len() {
        let camp = turn.world.state().camps()[i];
        if camp.tribe.is_none() {
            turn.initialize(camp.plot);
            if !turn.world.state().board().has_camp(camp.plot) {
                continue;
            }
        }
        i += 1;
    }
    if turn.world.state().board().camp_regions().is_empty() {
        use super::super::regions;
        let analysis = regions::analyze(turn.world.board());
        regions::assign(turn.world, Vec::new(), analysis);
    }
    let mut map = turn.world.runtime_mut().camp_map.take().unwrap_or_default();
    let draws = map.evaluate(turn.world.state());
    for _ in 0..draws {
        let w = &mut *turn.world;
        let mut rng = w.state().rng().gameplay;
        let plot = map.draw(&mut rng);
        w.set_gameplay_rng(rng);
        let Some(plot) = plot else {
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
        turn.initialize(plot);
        // XP2 announces the placement even if a failed clan name draw
        // already removed the improvement.
        announce(turn.world, plot);
    }
    turn.world.runtime_mut().camp_map = Some(map);
    for i in 0..turn.world.state().camps().len() {
        if let Some(id) = turn.world.state().camps()[i].tribe {
            super::clans::advance(turn.world, owner, id);
            turn.advance(id);
        }
    }
    if !turn.world.state().clan_seats().is_empty() {
        super::clans::convert(turn.world, owner);
    }
    super::clans::live::claims(turn.world, owner);
}

/// Manager::OnCombatOccurred requires two units. Noncombat removals and
/// district fire do not dispatch this tribe callback.
pub(crate) fn combat_loss(world: &mut WorldMut<'_>, winner: UnitId, loser: UnitId) {
    let Some(lost) = world.state().units().get(loser) else {
        return;
    };
    if let Some(id) = lost.tribe {
        let support = world.rules().unit(lost.kind).formation == FormationClass::Support;
        world.record_tribe_member_lost(id, loser, support);
    } else if let Some(id) = world.state().units().get(winner).and_then(|u| u.tribe) {
        world.change_tribe_boldness(id, 15);
    }
}

/// ClansManager::OnGameTurnEnded. Only occupied camps retaliate.
pub(crate) fn reprisals(world: &mut WorldMut) {
    let state = world.state();
    if state.clan_claim_counter().is_none() {
        return;
    }
    let Some(owner) = state
        .players()
        .iter()
        .find_map(|(id, p)| (p.kind == crate::state::PlayerKind::Barbarian).then_some(id))
    else {
        return;
    };
    let mut a = Activation { world, owner };
    for i in 0..a.world.state().tribes().len() {
        let t = &a.world.state().tribes()[i];
        if !t.alive || t.clan_raids.last().map(|x| x.1) != Some(a.world.state().turn()) {
            continue;
        }
        let id = TribeId::from_index(i);
        let camp = t.camp;

        let s = a.world.state();
        if !s
            .units_at(camp)
            .any(|unit| s.rules().unit(a.world.unit(unit).kind).on_primary_layer())
        {
            continue;
        }
        let mut foreign: Vec<_> = s
            .units_at(camp)
            .filter_map(|unit| {
                let u = s.units().get(unit)?;
                if u.owner == owner && u.tribe == Some(id) {
                    return None;
                }
                let layer = s.rules().unit(u.kind).layer_mask();
                Some((
                    s.unit_layers().position(|l| l == layer),
                    s.arrival_order(unit),
                    unit,
                ))
            })
            .collect();
        foreign.sort_unstable();
        for (_, _, unit) in foreign {
            crate::movement::placement::expel_from_camp(a.world, unit);
        }

        if let Some(defender) = a.defender(id) {
            a.world.set_tribe_defender(id, defender);
        }
    }
}
