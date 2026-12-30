//! Resident diplomatic missions. A proposal is not a payment or a source
//! of information until the host accepts it.
use crate::WorldMut;
use crate::state::{
    GameState, PlayerKind,
    diplomacy::{DiplomaticMission as Mission, Representation},
};
use c6_core::{EntityId, PlayerId};
use c6_rules::{CompiledRules, DistrictRole, StockIds};

pub fn available(
    ids: StockIds,
    s: &GameState,
    sender: PlayerId,
    host: PlayerId,
) -> Option<Mission> {
    if !super::statements::partners(s, sender, host) || super::sessions::busy(s, sender, host) {
        return None;
    }
    let rel = s.diplomacy().get(sender, host);
    if rel.representation != Representation::None
        || rel.history.denounced_on.is_some()
        || s.diplomacy()
            .get(host, sender)
            .history
            .denounced_on
            .is_some()
    {
        return None;
    }
    let p = s.players().get(sender)?;
    let mission = if p.has_civic(ids.c_diplomatic_service) {
        Mission::Embassy
    } else {
        Mission::Delegation
    };
    (p.gold >= mission.cost(s.game_speed())).then_some(mission)
}

pub fn pending(s: &GameState, host: PlayerId, sender: PlayerId) -> Option<Mission> {
    if !super::statements::partners(s, sender, host) {
        return None;
    }
    match s.diplomacy().get(sender, host).representation {
        Representation::Proposed(kind) => Some(kind),
        _ => None,
    }
}

pub(crate) fn answer(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    sender: PlayerId,
    host: PlayerId,
    kind: Mission,
    accept: bool,
) -> bool {
    let amount = kind.cost(w.state().game_speed());
    if !accept || w.state().players().get(sender).unwrap().gold < amount {
        w.set_representation(sender, host, Representation::None);
        return false;
    }
    *w.player_mut(sender).unwrap().gold_mut() -= amount;
    *w.player_mut(host).unwrap().gold_mut() += amount;
    w.set_representation(sender, host, Representation::Present(kind));
    use super::intelligence::gossip::{Gossip, notify};
    notify(
        w,
        match kind {
            Mission::Delegation => Gossip::Delegation,
            Mission::Embassy => Gossip::Embassy,
        },
        host,
        Some(sender),
    );
    if kind == Mission::Embassy
        && let Some(center) = w
            .state()
            .players()
            .get(host)
            .and_then(|p| w.state().cities().get(p.capital))
            .map(|c| c.plot)
    {
        crate::visibility::reveal_capital(r, w, sender, center);
    }
    true
}

pub(crate) fn expire(w: &mut WorldMut<'_>, sender: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let host = PlayerId::from_index(i);
        if matches!(
            w.state().diplomacy().get(sender, host).representation,
            Representation::Present(Mission::Delegation)
                | Representation::Proposed(Mission::Delegation)
        ) {
            w.set_representation(sender, host, Representation::None);
        }
    }
}

pub(crate) fn favor(r: &CompiledRules, s: &GameState, host: PlayerId) -> i32 {
    let Some(p) = s.players().get(host) else {
        return 0;
    };
    if !p
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| s.districts().get(id))
        .any(|d| {
            d.completed && !d.pillaged && r.district(d.kind).role == DistrictRole::DiplomaticQuarter
        })
    {
        return 0;
    }
    s.players()
        .iter()
        .filter(|(id, p)| {
            *id != host
                && p.alive
                && p.kind == PlayerKind::Major
                && matches!(
                    s.diplomacy().get(*id, host).representation,
                    Representation::Present(_)
                )
        })
        .count() as i32
}
