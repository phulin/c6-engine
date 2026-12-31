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

/// CountLocalResourceTypes uses visible resources assigned to this city in
/// its three rings. Any intact improvement qualifies. Districts do not count.
pub(crate) fn improved_types(
    ctx: &super::Evaluation,
    class: Option<c6_rules::ResourceClass>,
) -> c6_core::BitMask64 {
    let (rules, state) = (ctx.rules, ctx.state);
    let Some(city) = ctx.city else {
        return c6_core::BitMask64::EMPTY;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return c6_core::BitMask64::EMPTY;
    };
    let board = state.board();
    let mut counted = c6_core::BitMask64::default();
    for p in resource_plots(state, city) {
        let Some(kind) = board.resource(p) else {
            continue;
        };
        let resource = rules.resource(kind);
        if class.is_none_or(|k| resource.class == k)
            && !counted.contains(kind.index())
            && state.sees_resource(owner, resource)
            && board.improvement(p).is_some()
            && !board.is_improvement_pillaged(p)
        {
            counted.insert(kind.index());
        }
    }
    counted
}

pub(super) fn industry(
    eval: super::Evaluation<'_, '_>,
    required: Option<c6_rules::IndustryEffect>,
    corporation: bool,
) -> bool {
    let super::Evaluation {
        state, rules, city, ..
    } = eval;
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
