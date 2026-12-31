use crate::state::{City, GameState};
use c6_core::PlotId;
use c6_rules::{CompiledRules, ResourceClass};

pub(super) fn assigned_plots<'a>(
    state: &'a GameState,
    city: &'a City,
) -> impl Iterator<Item = PlotId> + 'a {
    let b = state.board();
    city.territory.iter().copied().filter(move |&p| {
        b.city_owner(p) == Some(city.id)
            && b.geometry().distance(city.plot, p) <= crate::economy::CITY_WORK_RADIUS
    })
}

// XP2 compares working-city IDs without the owner, unlike normal territory checks.
fn resource_plots<'a>(state: &'a GameState, city: &'a City) -> impl Iterator<Item = PlotId> + 'a {
    let b = state.board();
    b.geometry().city_plots(city.plot).filter(move |&p| {
        let Some(id) = b.city_owner(p) else {
            return false;
        };
        id == city.id
            || (b.owner(p) != Some(city.owner)
                && b.owner(p).and_then(|other| {
                    state
                        .players()
                        .get(other)?
                        .city_with_same_local_id(state.players().get(city.owner)?, city.id)
                }) == Some(id))
    })
}

/// CountLocalResources uses the working city's owner's knowledge, even for
/// foreign offers. Multiple deposits count separately, improved or otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LocalResources([u8; 4]);

impl LocalResources {
    pub(crate) fn count(rules: &CompiledRules, state: &GameState, city: &City) -> Self {
        let mut counts = Self([0; 4]);
        if let Some(owner) = state.resource_visibility(city.owner) {
            for plot in resource_plots(state, city) {
                if let Some(k) = state.board().resource(plot) {
                    let def = rules.resource(k);
                    if owner.sees_resource(def) {
                        counts.0[def.class as usize] += 1;
                    }
                }
            }
        }
        counts
    }

    pub(super) fn get(self, class: ResourceClass) -> u8 {
        self.0[class as usize]
    }
}

/// CountLocalResourceTypes accepts any intact improvement, excluding districts.
fn improved<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
) -> impl Iterator<Item = c6_core::ResourceKind> + 'a {
    let b = state.board();
    let owner = state.players().get(city.owner).unwrap();
    resource_plots(state, city).filter_map(move |p| {
        let k = b.resource(p)?;
        (b.improvement(p).is_some()
            && !b.is_improvement_pillaged(p)
            && state.sees_resource(owner, rules.resource(k)))
        .then_some(k)
    })
}

pub(crate) fn improved_types(
    ctx: &super::Evaluation,
    class: Option<ResourceClass>,
) -> c6_core::BitMask64 {
    let mut counted = c6_core::BitMask64::EMPTY;
    if let Some(city) = ctx.city {
        for k in improved(ctx.state.rules(), ctx.state, city) {
            if class.is_none_or(|c| ctx.state.rules().resource(k).class == c) {
                counted.insert(k.index());
            }
        }
    }
    counted
}

pub(crate) fn resource_faith(r: &CompiledRules, s: &GameState, city: &City) -> i32 {
    let mut counts = [0i32; 64];
    for k in improved(r, s, city) {
        counts[k.index()] += 1;
    }
    counts.iter().map(|n| n * n).sum()
}

pub(super) fn industry(
    eval: super::Evaluation<'_>,
    required: Option<c6_rules::IndustryEffect>,
    corporation: bool,
) -> bool {
    let super::Evaluation { state, city, .. } = eval;
    let rules = state.rules();
    let Some(mode) = &rules.industry else {
        return false;
    };
    let Some(city) = city else {
        return false;
    };
    let b = state.board();
    city.owner == eval.owner()
        && city.territory.iter().any(|&plot| {
            b.improvement(plot)
                == Some(if corporation {
                    mode.corporation
                } else {
                    mode.kind
                })
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot)
                    .and_then(|k| mode.effects[k.index()])
                    .is_some_and(|effect| required.is_none_or(|e| e == effect))
        })
}

impl LocalResources {
    pub(crate) fn surveyed(rules: &CompiledRules, state: &GameState, city: &City) -> Self {
        let mut counts = Self::count(rules, state, city);
        counts.0[ResourceClass::Artifact as usize] = 0;
        counts.0[ResourceClass::Bonus as usize] = 0;
        counts
    }
}

pub(crate) fn specialties(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    trade: bool,
) -> u8 {
    city.districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| d.completed && (trade || !d.pillaged) && rules.district(d.kind).specialty)
        .count() as u8
}
