//! XP2 random promotions are proposed once, when the promotion is earned.
//! Shuffle before sorting by prior selections so tied choices use gameplay RNG.
use crate::modifiers::{EvalContext, has_flag};
use c6_core::{BitMask192, PlayerId, PromotionKind, UnitId, UnitKind};
use c6_rules::{CompiledRules, RuleFlag};
use c6_state::WorldMut;

/// Class, duplication and any-parent checks apply to both choices and
/// direct grants, including promotions inherited when combining units.
pub(crate) fn eligible(
    r: &CompiledRules,
    class: c6_rules::UnitClass,
    earned: &BitMask192,
    id: PromotionKind,
) -> bool {
    r.promotions.get(id.index()).is_some_and(|p| {
        p.unit_class == class
            && !earned.contains(id.index())
            && (p.parents.is_empty() || p.parents.iter().any(|k| earned.contains(k.index())))
    })
}

pub(crate) fn unlimited(
    r: &CompiledRules,
    s: &c6_state::GameState,
    owner: PlayerId,
    kind: UnitKind,
) -> bool {
    let mut ctx = EvalContext::for_player(owner);
    ctx.target_unit_kind = Some(kind);
    has_flag(r, s, RuleFlag::UnlimitedPromotionChoices, &ctx)
}

fn draw(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: UnitKind,
) -> Option<[PromotionKind; 3]> {
    if unlimited(r, w.state(), owner, kind) {
        return None;
    }
    let class = r.unit(kind).promotion_class;
    let mut pool: Vec<_> = r
        .promotions
        .iter()
        .filter(|p| p.unit_class == class)
        .map(|p| p.kind)
        .collect();
    let mut shuffled = Vec::with_capacity(pool.len());
    while !pool.is_empty() {
        let index = w.gameplay_rng().below(pool.len() as u32) as usize;
        shuffled.push(pool.remove(index));
    }
    let player = w.state().players().get(owner)?;
    shuffled.sort_by_key(|&k| {
        player
            .promotion_history
            .iter()
            .find(|(id, _)| *id == k)
            .map_or(0, |&(_, n)| n)
    });
    shuffled.get(..3)?.try_into().ok()
}

pub(crate) fn spy(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: UnitKind,
) -> BitMask192 {
    let choices = draw(r, w, owner, kind);
    let mut mask = BitMask192::default();
    for p in &r.promotions {
        if p.unit_class == r.unit(kind).promotion_class
            && choices.is_none_or(|set| set.contains(&p.kind))
        {
            mask.insert(p.kind.index());
        }
    }
    mask
}

pub(crate) fn offer(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    if u.can_promote() {
        return;
    }
    let choices = draw(r, w, u.owner, u.kind);
    w.edit_unit(id, |u| {
        u.promotion_choices = choices;
        u.xp = u.xp_for_next_level();
    });
}

pub(crate) fn selected(w: &mut WorldMut<'_>, owner: PlayerId, promotion: PromotionKind) {
    if let Some(mut p) = w.player_mut(owner) {
        if let Some((_, n)) = p
            .promotion_history_mut()
            .iter_mut()
            .find(|(k, _)| *k == promotion)
        {
            *n += 1;
        } else {
            p.promotion_history_mut().push((promotion, 1));
        }
    }
}

/// SetPromotion fires the same signal for a chosen promotion, a direct
/// grant and each promotion restored after upgrading. Only Promote spends
/// movement, heals and advances the level.
pub(crate) fn set(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, p: PromotionKind) {
    w.edit_unit(id, |u| {
        u.promotions.insert(p.index());
    });
    crate::diplomacy::intelligence::gossip::promoted(r, w, id, p);
}

// GrantPromotion records selection frequency without consuming a choice,
// changing level or clearing an already generated proposal.
pub(crate) fn grant(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, p: PromotionKind) {
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    if !eligible(r, r.unit(u.kind).promotion_class, &u.promotions, p) {
        return;
    }
    // Only classes with random proposals have selection counters.
    if matches!(
        r.unit(u.kind).promotion_class,
        c6_rules::UnitClass::Apostle | c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Spy
    ) {
        selected(w, u.owner, p);
    }
    set(r, w, id, p);
}

pub(crate) fn wonder_promotions<'a>(
    r: &'a CompiledRules,
    s: &'a c6_state::GameState,
    owner: PlayerId,
) -> impl Iterator<Item = PromotionKind> + 'a {
    r.wonders.iter().filter_map(move |wonder| {
        let promotion = wonder.grants_promotion?;
        let city = s.operating_wonder_city(wonder.kind)?;
        (s.cities().get(city)?.owner == owner).then_some(promotion)
    })
}

pub(crate) fn new_unit(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    let owner = w.state().units().get(id).unwrap().owner;
    let promotions = wonder_promotions(r, w.state(), owner).collect::<Vec<_>>();
    for p in promotions {
        grant(r, w, id, p);
    }
}

pub(crate) fn wonder_acquired(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: c6_core::CityId,
    kind: c6_core::WonderKind,
) {
    let Some(p) = r.wonder(kind).grants_promotion else {
        return;
    };
    let owner = w.state().cities().get(city).unwrap().owner;
    let units = w.state().players().get(owner).unwrap().units.clone();
    for id in units {
        grant(r, w, id, p);
    }
}
