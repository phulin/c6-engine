//! Formation movement permits projected obstructions after turn one
//! (0x1000) or an attackable opponent on the final edge (0x10).
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Projection<'a> {
    pub ring: Option<(PlotId, u32)>,
    pub policy: RoutePolicy,
    pub u: &'a Unit,
    pub state: &'a GameState,
    pub prefer_land: bool,
    pub visible: &'a c6_core::BitSet,
    pub revealed: &'a c6_core::BitSet,
}
impl Projection<'_> {
    pub fn can_attack(&self) -> bool {
        self.policy.attack != AttackPermission::None
    }
    /// Personal readiness is only relevant to an attack preview. An issued
    /// MoveTo searches with the formation and tests combat on the final step.
    pub fn valid_attack(&self, from: Arrival, to: PlotId, refill: Option<Mp>) -> bool {
        // The origin is always a valid starting node, but an attack
        // still requires a legal stop there. A newly trained unit can
        // crowd a garrison (Standard 43, 68240). Later nodes have
        // already passed the projected stacking check.
        if from.plot == self.u.plot && crate::movement::orders::observed_crowded(self.state, self.u)
        {
            return false;
        }
        if self.policy.attacking() {
            return true;
        }
        let Some(pool) = from.unit_remaining else {
            return false;
        };
        let mut preview = *self.u;
        preview.plot = from.plot;
        preview.embarked = from.embarked;
        preview.movement = refill.unwrap_or(pool);
        if refill.is_some() || from.turn > 0 {
            preview.attacks_remaining = crate::combat::attacks_per_turn(self.state, self.u);
        }
        let def = self.state.rules().unit(preview.kind);
        let mode = if def.religious_strength > 0 {
            c6_rules::AttackMode::Theological
        } else {
            c6_rules::AttackMode::Melee
        };
        let approach = if from.land_remaining.is_none() && preview.escort.is_some() {
            crate::combat::Approach::Landed
        } else {
            crate::combat::Approach::Projected
        };
        crate::combat::prepare_attack_from(self.state, preview.owner, &preview, mode, to, approach)
            .is_ok()
    }
    /// Project hostile blockers for this entry. A true result requires
    /// arrival on a future turn.
    pub fn project_blockers(
        &self,
        q: &Query<'_>,
        profile: &UnitMoveProfile,
        from: Arrival,
        to: PlotId,
        edge: &mut Edge,
    ) -> Option<bool> {
        // IsValidLocation checks foreign defenders even at peace. A
        // formation starting embarked cannot pass an embarked foreign unit on its layer.
        if edge.occupants.embarked_layers != 0
            && edge.to.water()
            && profile
                .moving_members()
                .any(|m| m.started_embarked && m.stack & edge.occupants.embarked_layers != 0)
        {
            return None;
        }
        // BreadthFirstPathValid forces a combat stop at an enemy
        // district even outside current sight. Use the remembered site.
        if !self.visible.contains(to.index()) && !(q.planning() && edge.guarded == Some(true)) {
            return Some(false);
        }
        let district = edge.guarded == Some(true);
        // Rival religious units are defenders even in peacetime. The
        // projected path may cross them after turn one (Windows 53, 854395).
        let religious = profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
            && edge.occupants.foreign_religious();
        let transit = self.policy.ignore_future && q.goal != Some(to);
        // AreRivalUnits requires different religions even on an issued
        // attack. A peaceful unit of the same faith still occupies the stop.
        let theology = religious
            && self.state.units_at(to).any(|id| {
                self.state.units().get(id).is_some_and(|u| {
                    u.owner != self.u.owner
                        && self.state.rules().unit(u.kind).religious_strength > 0
                        && u.religion != self.u.religion
                        && !self.state.same_team(self.u.owner, u.owner)
                })
            });
        if !district && !theology && !edge.occupants.enemy(profile.formations) {
            // A peaceful Apostle of the same faith occupies a stop but
            // is not a rival for PathValid (Windows 59, 483026 and 749533).
            if religious && q.goal != Some(to) {
                edge.occupants.allow_religious_transit();
            }
            return Some(false);
        }
        // PathValid requires an attacking formation even for an exposed
        // civilian. A lone support unit can capture on entry but cannot
        // plan a route into a visible enemy (Windows 60, 1454586).
        if !profile.moving_members().any(|m| m.projects_attack) {
            return None;
        }
        // TestAttackInto can fail against an exposed civilian. MoveTo
        // still tries normal entry when IsEnemyAt finds no defender.
        if self.can_attack()
            && q.goal == Some(to)
            && !district
            && !theology
            && !edge.occupants.defender(profile.formations)
        {
            return Some(false);
        }
        // IsValidLocation with ALLOW_ATTACK still rejects a ranged-
        // dominant member at a defensible site and embarked duels.
        // PathDestValid already checked district access. An Apostle
        // can project a later arrival at a hostile city (58, 1090354).
        if !(q.planning()
            || transit
            || district && self.policy.ignore_future
            || self.can_attack() && q.goal == Some(to))
            || profile.moving_members().any(|m| {
                district && m.ranged_dominant
                    || m.started_embarked && m.stack & edge.occupants.embarked_layers != 0
            })
        {
            return None;
        }
        // PathValid walks back from a visible enemy city or defender
        // and validates the preceding stop. Projected movement treats
        // a stack reached in a later activation as vacated (Standard 117665).
        // An outpost alone is not an enemy city. MoveTo can attack
        // it in transit and restore the last valid stop (64, 2243659).
        if !from.can_stop
            && (district && edge.to.city()
                || edge.occupants.defender(profile.formations)
                || theology)
        {
            return None;
        }
        // Projecting a defender away does not open its host city or
        // encampment to a foreign formation (Windows 53, 1238729).
        if district {
            edge.guarded = None;
        }
        if theology {
            edge.occupants.clear_religious();
        }
        edge.occupants.without_enemy();
        Some(!self.can_attack() && !q.planning())
    }
}
