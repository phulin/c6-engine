//! Formation movement permits projected obstructions after turn one
//! (0x1000) or an attackable opponent on the final edge (0x10).
use super::*;
use crate::movement::StepCost;

#[derive(Clone, Copy)]
pub(super) struct Projection<'a> {
    pub ring: Option<(PlotId, u32)>,
    pub origin: PlotId,
    pub policy: RoutePolicy,
    pub u: &'a Unit,
    pub rules: &'a CompiledRules,
    pub state: &'a GameState,
    pub runtime: &'a SimRuntime,
    pub prefer_land: bool,
    pub visible: &'a c6_core::BitSet,
    pub revealed: &'a c6_core::BitSet,
}
impl Projection<'_> {
    pub fn can_attack(&self) -> bool {
        self.policy.attack != AttackPermission::None
    }
    /// TestAttackInto uses the ordered unit, even if a different member
    /// supplied the formation's ability to attack. A spent attacker can
    /// approach for next turn, but cannot strike with a partner's points.
    pub fn valid_attack(&self, from: Arrival, to: PlotId, refill: Option<Mp>) -> bool {
        let Some(pool) = from.unit_remaining else {
            return false;
        };
        // The origin is always a valid starting node, but an attack
        // still requires a legal stop there. A newly trained unit can
        // crowd a garrison (Standard 43, 68240). Later nodes have
        // already passed the projected stacking check.
        if from.plot == self.u.plot
            && crate::movement::orders::observed_crowded(
                crate::World::from_parts(self.rules, self.state, self.runtime),
                self.u,
            )
        {
            return false;
        }
        let mut preview = *self.u;
        preview.plot = from.plot;
        preview.embarked = from.embarked;
        preview.movement = refill.unwrap_or(pool);
        if refill.is_some() || from.turn > 0 {
            preview.attacks_remaining =
                crate::combat::attacks_per_turn(self.rules, self.state, self.u);
        }
        let def = self.rules.unit(preview.kind);
        // An issued ALLOW_ATTACK can approach a defender. A preview
        // must not advertise this as an available melee attack. The
        // actual shot still requires a separate ranged attack order
        // (Standard seed 45, actions 95156 and 95212).
        let mode = if def.religious_strength > 0 {
            c6_rules::AttackMode::Theological
        } else if self.policy.attack == AttackPermission::Issued
            && !def.supports_attack_mode(c6_rules::AttackMode::Melee)
            && def.supports_attack_mode(c6_rules::AttackMode::Ranged)
        {
            c6_rules::AttackMode::Ranged
        } else {
            c6_rules::AttackMode::Melee
        };
        let approach = if from.land_remaining.is_none() && preview.escort.is_some() {
            crate::combat::Approach::Landed
        } else {
            crate::combat::Approach::Projected
        };
        crate::combat::prepare_attack_from(
            crate::World::from_parts(self.rules, self.state, self.runtime),
            preview.owner,
            &preview,
            mode,
            to,
            approach,
        )
        .is_ok()
    }
}
impl Projection<'_> {
    pub fn step<const SOLO: bool>(
        &self,
        q: &Query<'_>,
        profile: &UnitMoveProfile,
        from: Arrival,
        to: PlotId,
        mut edge: Edge,
        embarked: bool,
    ) -> Option<(StepCost, bool)> {
        let ordinary = || {
            q.nav
                .step_edge::<SOLO>(profile, edge, to, embarked)
                .map(|step| (step, false))
        };
        if to == self.origin {
            return None;
        }
        // BreadthFirstPathValid forces a combat stop at an enemy
        // district even outside current sight. Use the remembered site.
        if !self.visible.contains(to.index()) && !(q.planning() && edge.guarded == Some(true)) {
            return ordinary();
        }
        let district = edge.guarded == Some(true);
        let theology = self.can_attack()
            && q.goal == Some(to)
            && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
            && edge.occupants.foreign_religious();
        if !district && !theology && !edge.occupants.enemy(profile.formations) {
            return ordinary();
        }
        // TestAttackInto can fail against an exposed civilian. MoveTo
        // still tries normal entry when IsEnemyAt finds no defender.
        if self.can_attack()
            && q.goal == Some(to)
            && !district
            && !theology
            && !edge.occupants.defender(profile.formations)
        {
            return ordinary();
        }
        // IsValidLocation with ALLOW_ATTACK still rejects a ranged-
        // dominant member at a defensible site and embarked duels.
        if !(q.planning()
            || self.policy.ignore_future
            || self.can_attack() && q.goal == Some(to) && edge.dir != 6)
            || !profile.moving_members().any(|m| m.projects_attack)
            || profile.moving_members().any(|m| {
                district && m.ranged_dominant
                    || m.started_embarked && edge.occupants.embarked_defender
            })
        {
            return None;
        }
        // PathValid walks back from a visible enemy city or defender
        // and validates the preceding stop. Projected movement treats
        // a stack reached in a later activation as vacated (Standard 117665).
        if !from.can_stop && (district || edge.occupants.defender(profile.formations) || theology) {
            return None;
        }
        edge.guarded = None;
        if theology {
            edge.occupants.clear_religious();
        }
        edge.occupants.without_enemy();
        let mut step = profile.step(edge, embarked)?;
        step.triggers_zoc = q.nav.in_control_zone(profile, to, step.next_embarked);
        Some((step, !self.can_attack() && !q.planning()))
    }
}
