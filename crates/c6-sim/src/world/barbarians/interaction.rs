//! XP2 RaidClan and DisperseClan unit commands.
use c6_core::{EntityId, PlayerId, PlotId, TribeId, UnitId};
use c6_rules::{CompiledRules, barbarians::ClanKind};
use c6_state::{GameState, PlayerKind, WorldMut};

pub(crate) fn tribe(s: &GameState, plot: PlotId) -> Option<TribeId> {
    // XP2 GetTribeByCampLocation searches the chronological ledger. A
    // replacement camp has its own recruits, but location-based actions
    // still address the first tribe, even after dispersal or conversion.
    s.tribes()
        .iter()
        .position(|t| t.camp == plot)
        .map(TribeId::from_index)
}

/// UnitMoved follows placement (including initial placement), independently
/// of whether the barbarians gained sight of the arriving unit.
pub(crate) fn arrival(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: PlotId,
    future: &[crate::visibility::units::Change],
) {
    let s = w.state();
    if s.clan_claim_counter().is_none()
        || s.players()
            .get(owner)
            .is_none_or(|p| p.kind == PlayerKind::Barbarian)
    {
        return;
    }
    let neighbors = s.board().geometry().neighbors_raw(plot);
    for p in neighbors {
        if p.is_some()
            && let Some(id) = crate::visibility::units::camp_at(w.state(), p, future)
        {
            w.edit_tribe(id, |t| t.add_incite_target(owner));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClanOptions {
    pub raid_gold: Option<i64>,
}

/// None if Disperse is unavailable. Otherwise returns the optional Raid
/// reward in whole Gold. Unnamed camps can only be dispersed.
pub fn clan_options(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
) -> Option<ClanOptions> {
    s.clan_claim_counter()?;
    let u = s.units().get(id)?;
    if u.owner != actor
        || u.movement.is_zero()
        || !r.unit(u.kind).is_combat()
        || !s.board().has_camp(u.plot)
    {
        return None;
    }
    let p = s.players().get(actor)?;
    if p.kind == PlayerKind::Barbarian {
        return None;
    }
    let raid = tribe(s, u.plot).and_then(|id| {
        let t = &s.tribes()[id.index()];
        t.clan?;
        if t.clan_raids
            .iter()
            .rev()
            .find(|(a, _)| *a == actor)
            .is_some_and(|(_, turn)| s.turn().saturating_sub(*turn) < ClanKind::RAID_INTERVAL)
        {
            return None;
        }
        let human = (p.kind == PlayerKind::Major)
            .then_some(p.human_difficulty)
            .flatten();
        Some(i64::from(
            s.game_speed()
                .adjust(c6_rules::barbarians::dispersal_gold(human) as i32),
        ))
    });
    Some(ClanOptions { raid_gold: raid })
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    raid: Option<(TribeId, i64)>,
}

pub(crate) fn prepare(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
    raid: bool,
) -> Option<Plan> {
    let gold = clan_options(r, s, actor, unit)?.raid_gold;
    let plot = s.units().get(unit)?.plot;
    Some(Plan {
        actor,
        unit,
        plot,
        raid: if raid {
            Some((tribe(s, plot)?, gold?))
        } else {
            None
        },
    })
}

impl Plan {
    pub(crate) fn apply(self, r: &CompiledRules, w: &mut WorldMut<'_>) {
        let Self {
            actor,
            unit,
            plot,
            raid,
        } = self;
        // Both clan commands finish only the issuer. Escort members
        // share the moved flag and retain their individual balances.
        crate::movement::finish_preserving_activity(w, unit);
        if let Some((id, gold)) = raid {
            *w.player_mut(actor).unwrap().gold_mut() += 100 * gold;
            let turn = w.state().turn();
            w.edit_tribe(id, |t| {
                let c = t.clan.as_mut().unwrap();
                c.conversion_points = c
                    .conversion_points
                    .saturating_sub(ClanKind::RAID_CONVERSION_LOSS);
                t.clan_raids.push((actor, turn));
            });
        } else if super::disperse(r, w, actor, plot, Some(unit)) {
            w.report_camp_cleared(actor, plot);
        }
    }
}

pub(super) fn rewards(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    unit: UnitId,
    tribe: Option<TribeId>,
) {
    use crate::progression::{boost_tech, experience};
    if let Some(id) = tribe {
        let t = &w.state().tribes()[id.index()];
        let mut order = t.theft_order.clone();
        // Imported private knowledge may have only a membership mask.
        if let Some(c) = t.clan {
            for i in c.stolen.iter_ones() {
                let tech = r.techs[i].kind;
                if !order.contains(&tech) {
                    order.push(tech);
                }
            }
        }
        for tech in order {
            // Techs::TriggerBoost sets the flag before visiting Boost rows.
            // A root technology has no row and earns no science or quest.
            if r.tech(tech).has_boost {
                boost_tech(r, w, actor, tech);
            } else if let Some(mut p) = w.player_mut(actor)
                && !p.has_tech(tech)
            {
                // Without a Boost row the flag is silent.
                p.tech_boosts_mut().insert(tech.index());
            }
        }
    }
    if w.state()
        .units()
        .get(unit)
        .is_some_and(|u| experience::eligible(r, u))
    {
        experience::change(w, unit, ClanKind::DISPERSE_XP);
    }
}

#[cfg(test)]
mod tests {
    use super::super::scenarios::{BARB, CAMP, setup};
    use super::*;
    use c6_rules::{
        barbarians::{TribeKind, TribeName},
        stock_rules,
    };
    use c6_state::DeltaLog;

    #[test]
    fn raid_expel_and_replace_only_if_still_occupied() {
        let (r, i) = stock_rules();
        for leave in [false, true] {
            let mut s = setup();
            let mut log = DeltaLog::new();
            let mut w = s.world_mut(&mut log);
            w.set_clan_claim_counter(0);
            let id = w
                .start_tribe(
                    CAMP,
                    TribeName {
                        kind: TribeKind::Clan(ClanKind::Hills),
                        number: 1,
                    },
                )
                .unwrap();
            let actor = PlayerId::new(1);
            let unit = crate::world::spawn_unit(r, &mut w, actor, i.warrior, CAMP, None);
            prepare(r, w.state(), actor, unit, true)
                .unwrap()
                .apply(r, &mut w);
            if leave {
                w.move_unit(unit, PlotId::new(104));
            } else {
                // Isolate expulsion from movement spent raiding.
                w.edit_unit(unit, |u| {
                    u.has_moved = false;
                    u.movement = u.movement_start;
                });
            }
            let mut rt = crate::SimRuntime::rebuild(&s);
            log.clear();
            super::super::reprisals(r, &mut s, &mut log, &mut rt);
            assert_ne!(s.units().get(unit).unwrap().plot, CAMP);
            let t = &s.tribes()[id.index()];
            assert_eq!(t.defender.is_some(), !leave);
            if !leave {
                let expelled = s.units().get(unit).unwrap();
                assert!(expelled.has_moved && expelled.movement.is_zero());
                let d = s.units().get(t.defender).unwrap();
                assert_eq!((d.owner, d.plot, d.tribe), (BARB, CAMP, Some(id)));
            }
        }
    }
}
