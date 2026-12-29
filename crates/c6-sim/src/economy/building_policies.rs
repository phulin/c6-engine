//! CityHasHighAdjacencyDistrict listens to district construction and
//! destruction in its subject city. Plot changes and SetPillaged alone
//! change the district yield, but leave the attached requirement alone.
use c6_core::{CityId, PlayerId, PlotId, PolicyKind};
use c6_rules::{Channel, CompiledRules, DistrictRole, Predicate};
use c6_state::WorldMut;

fn role(r: &CompiledRules, card: PolicyKind) -> Option<DistrictRole> {
    r.policy(card).modifiers.iter().find_map(|m| {
        if m.channel == Channel::BuildingYieldPercent
            && let Predicate::All(parts) = &m.predicate
            && let [
                Predicate::DistrictRole(role),
                Predicate::AdjacencyAtLeast(_),
            ] = parts.as_slice()
        {
            Some(*role)
        } else {
            None
        }
    })
}

pub(crate) fn attach(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, card: PolicyKind) {
    let Some(role) = role(r, card) else {
        return;
    };
    let cities = w.state().players().get(owner).unwrap().cities.clone();
    for city in cities {
        sample(r, w, city, card, role, None);
    }
}

pub(crate) fn refresh(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    update(r, w, city, None);
}

pub(crate) fn transfer(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let s = w.state();
    let last = s
        .cities()
        .get(city)
        // A later internal wonder district already saw the restored damage.
        .filter(|c| {
            !c.wonder_districts
                .iter()
                .any(|&(before, _)| before == c.districts.len())
        })
        .and_then(|c| c.districts.last())
        .and_then(|&id| s.districts().get(id))
        .filter(|d| d.pillaged)
        .map(|d| d.plot);
    update(r, w, city, last);

    // PlayerCities has applied flat changes and district construction
    // has evaluated adjacency. CopyBuildings overwrites both arrays, but
    // removal still subtracts the full effect. Keep the erased amounts
    // independent of subsequent card changes and adjacency samples.
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let p = s.players().get(c.owner).unwrap();
    let mut cards = c6_core::BitMask192::default();
    let mut percentages = Vec::new();
    for &card in &p.active_policies {
        if !p.has_policy_effects(card) {
            continue;
        }
        if r.policy(card)
            .modifiers
            .iter()
            .any(|m| m.channel == Channel::BuildingYieldChange)
        {
            cards.insert(card.index());
        }
        if let Some(role) = role(r, card)
            && let Some(d) = c
                .districts
                .iter()
                .filter_map(|&id| s.districts().get(id))
                .find(|d| r.district(d.kind).role == role)
        {
            let mut ctx = crate::modifiers::EvalContext::for_city(c.owner, city);
            ctx.plot = Some(d.plot);
            let n = crate::modifiers::sum_i32(
                r,
                s,
                c6_rules::TargetKind::City,
                Channel::BuildingYieldPercent,
                &ctx,
            );
            if n != 0 {
                percentages.push((role, n));
            }
        }
    }
    let faith = super::envoys::Schedule::new(r, s, c.owner).consulate_faith(r);
    if cards.count() != 0 || !percentages.is_empty() || faith != 0 {
        w.edit_city(city, |c| {
            c.erased_building_cards = cards;
            c.erased_consulate_faith = faith;
            c.erased_building_percent = percentages;
        });
    }
}

fn update(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, restoring: Option<PlotId>) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    let count = w
        .state()
        .players()
        .get(owner)
        .unwrap()
        .active_policies
        .len();
    for i in 0..count {
        let p = w.state().players().get(owner).unwrap();
        let card = p.active_policies[i];
        if let Some(role) = role(r, card)
            && p.has_policy_effects(card)
        {
            sample(r, w, city, card, role, restoring);
        }
    }
}

fn sample(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    card: PolicyKind,
    role: DistrictRole,
    restoring: Option<PlotId>,
) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    // GetDistrict permits replacements. It does not require completion.
    let value = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| r.district(d.kind).role == role)
        .map(|d| {
            if d.pillaged && restoring != Some(d.plot) {
                return 0;
            }
            let raw = super::adjacency::at_event(r, s, d.kind, d.plot, restoring);
            super::yields::buildings::adjacency_value(role, raw)
        });
    w.player_mut(owner)
        .unwrap()
        .set_policy_adjacency(city, card, value);
}
