//! Single unified modifier evaluator for c6-sim.
//! Ordinary reads combine settled contributions with live requirements.

mod amounts;
mod channels;
pub(crate) use channels::district_bonus;
mod conversions;
#[cfg(test)]
mod plots;
mod resources;
use crate::state::{GameState, PlayerKind};
use c6_core::{CityId, EntityId, PlayerId, PlotId, Yields};
use c6_rules::{AttackMode, Channel, CompiledModifier, ModifierOp, ModifierSource, TargetKind};
mod tables;
pub(crate) use tables::{Effects, UnitEffects, building_tier_changed, grants};
mod evaluation;
pub use evaluation::Evaluation;

pub(crate) use resources::{
    LocalResources, improved_types, resource_faith, resource_plots, specialties,
};

pub(crate) fn recent(now: u32, event: Option<u32>, duration: u32) -> bool {
    event.is_some_and(|t| t > 0 && now.saturating_sub(t) <= duration)
}

#[derive(Clone, Copy, Debug)]
pub struct CombatEvalFacts<'r> {
    pub attacking: bool,
    pub detached: bool,
    pub method: Option<AttackMode>,
    pub opponent: Option<&'r c6_rules::UnitDef>,
    pub opponent_fortified: bool,
    pub opponent_is_barbarian: bool,
    pub opponent_is_wounded: bool,
    pub opponent_is_site: bool,
    pub attacker_plot: PlotId,
    pub defender_plot: PlotId,
}

mod movement;
pub(crate) use movement::{MovementSite, movement_bonuses};
mod conditions;
#[inline]
pub fn unit_bonus(state: &GameState, u: &crate::state::Unit, channel: Channel) -> i32 {
    let value = if let Some(t) = unit_table(state, u) {
        let base = t.scalar(TargetKind::Unit, channel);
        if t.has_rows(TargetKind::Unit, channel) {
            Evaluation::for_projected_unit(state, u, u.plot).installed_sum(
                t,
                TargetKind::Unit,
                channel,
                base,
            )
        } else {
            base
        }
    } else {
        Evaluation::for_projected_unit(state, u, u.plot).scalar_contributions(
            TargetKind::Unit,
            channel,
            |_, _| {},
        )
    };
    if channel == Channel::WoundPenaltyDiscount {
        value.min(100)
    } else {
        value
    }
}

#[inline]
pub fn has_ability(state: &GameState, u: &crate::state::Unit, flag: c6_rules::RuleFlag) -> bool {
    unit_abilities(state, u)(flag)
}

// A projected change of kind or owner uses the proposed sources instead.
// Movement asks about several flags on the same actor, so resolve it once.
#[inline]
fn unit_table<'a>(s: &'a GameState, u: &crate::state::Unit) -> Option<&'a tables::Table> {
    let current = s.units().get(u.id)?;
    if current.kind != u.kind || current.owner != u.owner {
        return None;
    }
    Some(&s.derived().effects.unit(u.id)?.unit)
}

#[inline]
pub(crate) fn unit_abilities<'a>(
    s: &'a GameState,
    u: &'a crate::state::Unit,
) -> impl Fn(c6_rules::RuleFlag) -> bool + 'a {
    let table = unit_table(s, u);
    move |flag| match table {
        Some(t) => {
            t.flags[flag as usize] != 0
                || (t.has_live_flag(flag)
                    && Evaluation::for_projected_unit(s, u, u.plot).live_flag(t, flag))
        }
        None => Evaluation::for_projected_unit(s, u, u.plot).projected_flag(flag),
    }
}

/// MovementModifiers::CanIgnoreRivers also governs melee defense.
#[inline]
pub(crate) fn ignores_rivers(state: &GameState, u: &crate::state::Unit) -> bool {
    let def = state.rules().unit(u.kind);
    def.flags.ignores_rivers
        || has_ability(state, u, c6_rules::RuleFlag::IgnoresRiverPenalty)
        || (def.religious_strength > 0
            && has_ability(state, u, c6_rules::RuleFlag::MissionaryTerrain))
}

impl Evaluation<'_> {
    pub(crate) fn experience_q8(&self) -> i32 {
        if let Some(table) = self.table(TargetKind::Unit) {
            return table.experience_q8;
        }
        let mut bonus = 0;
        self.scalar_contributions(TargetKind::Unit, Channel::ExperiencePercent, |_, amount| {
            bonus += (amount * 256).div_euclid(100);
        });
        bonus
    }

    pub fn has_flag(&self, flag: c6_rules::RuleFlag) -> bool {
        if let Some(table) = self.abilities() {
            return table.flags[flag as usize] != 0
                || (!table.ability_bits.is_empty() && self.live_flag(table, flag));
        }
        self.projected_flag(flag)
    }

    fn projected_flag(&self, flag: c6_rules::RuleFlag) -> bool {
        self.state
            .rules()
            .modifiers
            .flags(self.player.and_then(|p| p.leader), flag)
            .chain(
                self.grants()
                    .iter()
                    .copied()
                    .filter(|m| m.def.op == ModifierOp::SetFlag(flag)),
            )
            .any(|m| self.active(m))
    }
}
mod production;

pub(crate) fn on_or_adjacent_to_coast(state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    let coast = |p| b.terrain(p) == c6_rules::Terrain::Coast;
    coast(plot)
        || b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(coast)
}

pub(crate) fn coastal_wonders<'a>(
    state: &'a GameState,
    city: &'a crate::state::City,
) -> impl Iterator<Item = (usize, PlotId)> + 'a {
    city.wonder_districts
        .iter()
        .copied()
        .filter(|&(_, p)| on_or_adjacent_to_coast(state, p))
}

/// Sum scalar modifiers for `(target, channel)`.
impl Evaluation<'_> {
    #[inline(always)]
    pub fn sum_i32(&self, target: TargetKind, channel: Channel) -> i32 {
        if let Some(table) = self.table(target) {
            let base = table.scalar(target, channel);
            if !table.has_rows(target, channel) {
                return base;
            }
            return self.installed_sum(table, target, channel, base);
        }
        self.scalar_contributions(target, channel, |_, _| {})
    }
    #[inline(never)]
    pub(crate) fn scalar_contributions(
        &self,
        target: TargetKind,
        channel: Channel,
        record: impl FnMut(&CompiledModifier, i32),
    ) -> i32 {
        self.scalar_rows(0, self.matching(target, channel), record)
    }
    fn scalar_rows<'m>(
        &self,
        mut total: i32,
        rows: impl Iterator<Item = &'m CompiledModifier>,
        mut record: impl FnMut(&CompiledModifier, i32),
    ) -> i32 {
        for m in rows {
            let before = total;
            total = self.apply_amount(m, total);
            record(m, total.wrapping_sub(before));
        }
        total
    }

    /// Sum flat `AddYields(y)` modifiers for `(target, channel)`.
    #[inline(always)]
    pub fn sum_yields(&self, target: TargetKind, channel: Channel) -> Yields {
        let table = self.table(target);
        if let Some(t) = table
            && !t.has_rows(target, channel)
        {
            return t.base_yields(target, channel);
        }
        self.conditional_yields(table, target, channel)
    }

    #[inline(never)]
    fn conditional_yields(
        &self,
        table: Option<&tables::Table>,
        target: TargetKind,
        channel: Channel,
    ) -> Yields {
        if let Some(t) = table {
            return t.base_yields(target, channel) + self.installed_income(t, target, channel);
        }
        self.sum_entries(self.matching(target, channel), None)
    }

    // Keep power grants separate so dispatch only changes the powered
    // contribution. Buildings and their policy multipliers round separately.
    pub(crate) fn city_flat_yields(&self) -> (Yields, Yields) {
        let channel = Channel::YieldFlat;
        let t = self
            .table(TargetKind::City)
            .expect("city modifiers installed");
        let fixed = t.base_yields(TargetKind::City, channel);
        let (ordinary, powered) = self.flat_components(t);
        (fixed + ordinary, powered)
    }
}

pub fn is_barbarian_player(state: &GameState, player: PlayerId) -> bool {
    state
        .players()
        .get(player)
        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_rows_match_full_source_scan_for_every_promotion() {
        let mut state = crate::Simulator::new_stock(Default::default())
            .unwrap()
            .snapshot();
        let rules = state.rules();
        let owner = PlayerId::new(0);
        let uid = state.players().get(owner).unwrap().units[0];
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_policies(owner, rules.rules.policies.iter().map(|p| p.kind).collect());
        for promotion in
            std::iter::once(None).chain(rules.rules.promotions.iter().map(|p| Some(p.kind)))
        {
            w.clear_unit_promotions(uid);
            if let Some(p) = promotion {
                w.grant_unit_promotion(uid, p.index());
            };
            let s = w.state();
            let u = s.units().get(uid).unwrap();
            let leader = s.players().get(owner).unwrap().leader;
            let target = TargetKind::Unit;
            let channel = Channel::MovementAllowance;
            for (i, actual) in movement_bonuses(s, u).into_iter().enumerate() {
                let mut ctx = Evaluation::for_projected_unit(s, u, u.plot);
                ctx.movement = Some(MovementSite::ROWS[i]);
                let expected = rules
                    .modifiers
                    .slice(target, channel)
                    .iter()
                    .chain(rules.modifiers.traits(leader, target, channel))
                    .chain(
                        u.promotions
                            .iter_ones()
                            .flat_map(|i| rules.modifiers.promotion(rules.promotions[i].kind))
                            .filter(|m| m.def.target == target && m.def.channel == channel),
                    )
                    .filter(|m| ctx.active(m))
                    .fold(0i32, |v, m| match m.def.op {
                        ModifierOp::Add(n) => v.saturating_add(n),
                        _ => unreachable!(),
                    });
                assert_eq!(actual, expected, "row {i}, {promotion:?}");
            }
        }
    }
}
