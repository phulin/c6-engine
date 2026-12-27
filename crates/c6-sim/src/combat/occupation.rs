//! XP2 CondemnHeretic and PlunderTradeRoute operate on all eligible
//! occupants of one layer, after a military unit moves onto their plot.
use super::theology;
use crate::{GameEvent, SimRuntime, economy::trade};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_rules::{CompiledRules, Domain, UnitClass};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Condemn,
    Plunder,
}

impl Action {
    /// Preview only accounts for protection sources the observer can see.
    /// An actual order checks all guards once the attacker shares the tile.
    pub fn observed(
        self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
        target: &Unit,
    ) -> bool {
        let Some(player) = s.players().get(actor) else {
            return false;
        };
        let known = |u: &Unit| crate::visibility::sees_unit(r, s, player, u);
        known(target) && self.eligible(r, s, actor, target, known)
    }

    fn eligible(
        self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
        target: &Unit,
        known: impl Fn(&Unit) -> bool,
    ) -> bool {
        if target.owner == actor || target.hp <= 0 {
            return false;
        }
        let def = r.unit(target.kind);
        match self {
            Self::Condemn => {
                if def.class != UnitClass::Religious {
                    return false;
                }
                let Some(faith) = target.religion else {
                    return false;
                };
                s.religions().get(faith).is_some_and(|f| f.founder != actor)
                    && (s.is_at_war(actor, target.owner)
                        || s.congress().world_religion(faith) == Some(false))
            }
            Self::Plunder => {
                def.flags.is_trader
                    && s.is_at_war(actor, target.owner)
                    && !trade::protected(r, s, target, known)
            }
        }
    }

    pub fn validate(
        self,
        r: &CompiledRules,
        s: &GameState,
        rt: &SimRuntime,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<(), &'static str> {
        let u = s.units().get(id).ok_or("unknown unit")?;
        if u.owner != actor {
            return Err("unit not owned");
        }
        let def = r.unit(u.kind);
        if u.hp <= 0
            || u.movement.is_zero()
            || !def.is_combat()
            || def.domain == Domain::Air
            || (u.embarked && !def.flags.fights_embarked)
            || (s
                .players()
                .get(actor)
                .is_some_and(|p| p.human_difficulty.is_some())
                && !matches!(u.standing_order, StandingOrder::None))
        {
            return Err("unit cannot act on this plot");
        }
        rt.units_at(u.plot)
            .any(|other| {
                s.units()
                    .get(other)
                    .is_some_and(|target| self.eligible(r, s, actor, target, |_| true))
            })
            .then_some(())
            .ok_or("no eligible foreign unit on this plot")
    }

    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,
        rt: &SimRuntime,
        actor: PlayerId,
        id: UnitId,
        events: &mut Vec<GameEvent>,
    ) {
        let unit = *w.state().units().get(id).expect("validated military unit");
        // Runtime retains the original links until the entire command is applied.
        for other in rt.units_at(unit.plot) {
            let Some(target) = w.state().units().get(other).copied() else {
                continue;
            };
            if !self.eligible(r, w.state(), actor, &target, |_| true) {
                continue;
            }
            match self {
                Self::Condemn => {
                    let faith = target.religion.expect("eligible religious unit");
                    let favor = if w.state().congress().world_religion(faith) == Some(false) {
                        25
                    } else {
                        0
                    };
                    w.delay_unit_death(other);
                    theology::condemn(r, w, actor, &target);
                    if favor > 0
                        && let Some(mut p) = w.player_mut(actor)
                    {
                        *p.diplomatic_favor_mut() += favor;
                    }
                    events.push(GameEvent::HereticCondemned {
                        unit: id,
                        victim: other,
                        religion: faith,
                        favor,
                    });
                }
                Self::Plunder => {
                    let gold = trade::plunder(r, w, &unit, other);
                    if let Some(mut p) = w.player_mut(actor) {
                        p.change_gold(100 * i64::from(gold));
                    }
                    w.delay_unit_death(other);
                    events.push(GameEvent::TraderPlundered {
                        unit: id,
                        trader: other,
                        gold,
                    });
                }
            }
        }
        // Both commands use FinishMoves. They preserve the eligibility set
        // by movement earlier in the turn or by activation on this plot.
        w.edit_unit(id, |u| u.movement = MovementPoints::ZERO);
    }
}
