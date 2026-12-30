//! Cardiff's three player-city modifiers attach on patronage changes
//! and follow the operating state of each Harbor building independently.
use super::free_source_changed;
use crate::WorldMut;
use crate::modifiers::{self, EvalContext};
use crate::state::GameState;
use c6_core::{BitMask64, CityId, EntityId, PlayerId};
use c6_rules::{Alliance, Channel, CityState, Predicate, TargetKind};

/// A building can supply power through its own effects or through an
/// external CityHasBuilding requirement. Commissioning a consumer alone
/// must leave demand pending until the next power recalculation.
pub(crate) fn building_change(
    w: &mut WorldMut<'_>,
    city: CityId,
    change: impl FnOnce(&mut WorldMut<'_>),
) {
    let r = w.rules();
    let c = w.state().cities().get(city).unwrap();
    if c.ever_generated_power && c.pending_power_changes.is_empty() {
        change(w);
        return;
    }
    let ctx = EvalContext::for_city(c.owner, city);
    let supply =
        |s: &GameState| modifiers::sum_i32(r, s, TargetKind::City, Channel::CityPower, &ctx);
    let before = supply(w.state());
    change(w);
    if before != supply(w.state()) {
        free_source_changed(w, city);
    }
}

/// PlayerIsSuzerain is invalidated by influence and alliance signals.
/// Only a change in recipients attaches or removes the power effects.
pub(crate) struct Cardiff {
    minor: PlayerId,
    recipients: BitMask64,
}

impl Cardiff {
    pub(crate) fn before(s: &GameState, minor: PlayerId) -> Option<Self> {
        (s.players().get(minor)?.city_state == Some(CityState::Cardiff)).then(|| Self {
            minor,
            recipients: Self::recipients(s, minor),
        })
    }

    pub(crate) fn alliance(s: &GameState, kind: Option<Alliance>) -> Option<Self> {
        if kind != Some(Alliance::Economic) {
            return None;
        }
        s.players()
            .iter()
            .filter(|(_, p)| p.alive)
            .find_map(|(id, _)| Self::before(s, id))
    }

    fn recipients(s: &GameState, minor: PlayerId) -> BitMask64 {
        let mut mask = BitMask64::EMPTY;
        if let Some(owner) = s.suzerain(minor)
            && s.receives_suzerain_bonus(owner, minor)
        {
            mask.insert(owner.index());
            if let Some(ally) = s.ally_at_level(owner, Alliance::Economic, 3) {
                mask.insert(ally.index());
            }
        }
        mask
    }

    pub(crate) fn resolve(self, w: &mut WorldMut<'_>) {
        let r = w.rules();
        let now = Self::recipients(w.state(), self.minor);
        for seat in BitMask64(now.0 ^ self.recipients.0).iter_ones() {
            let actor = PlayerId::from_index(seat);
            // PlayerCities visits the owner's roster. On withdrawal the
            // suzerain test already fails, so check the building part only.
            let affected = w
                .state()
                .players()
                .get(actor)
                .unwrap()
                .cities_in_slot_order()
                .filter(|&id| {
                    let ctx = EvalContext::for_city(actor, id);
                    r.modifiers
                        .slice(TargetKind::City, Channel::CityPower)
                        .iter()
                        .any(|m| {
                            let Predicate::All(parts) = &m.def.predicate else {
                                return false;
                            };
                            parts.contains(&Predicate::ReceivesCityStateBonus(CityState::Cardiff))
                                && parts.iter().any(|site| {
                                    matches!(site, Predicate::HasBuilding(_))
                                        && modifiers::Evaluation::new(r, w.state(), &ctx)
                                            .matches(site)
                                })
                        })
                })
                .collect::<Vec<_>>();
            for city in affected {
                free_source_changed(w, city);
            }
        }
    }
}
