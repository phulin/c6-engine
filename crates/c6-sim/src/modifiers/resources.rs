use c6_core::PlotId;
use c6_rules::{CompiledRules, ResourceClass};
use c6_state::{City, GameState};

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

/// CountLocalResources uses the working city's owner's knowledge, even for
/// foreign offers. Multiple deposits count separately, improved or otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LocalResources([u8; 4]);

impl LocalResources {
    pub(crate) fn count(rules: &CompiledRules, state: &GameState, city: &City) -> Self {
        let mut counts = Self([0; 4]);
        if let Some(owner) = state.resource_visibility(city.owner) {
            for plot in assigned_plots(state, city) {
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

    /// Only these two classes contribute to a foreign endpoint quote.
    pub(crate) fn foreign(mut self) -> Self {
        self.0[ResourceClass::Artifact as usize] = 0;
        self.0[ResourceClass::Bonus as usize] = 0;
        self
    }

    pub(super) fn get(self, class: ResourceClass) -> u8 {
        self.0[class as usize]
    }
}

/// CountLocalResourceTypes uses visible resources assigned to this city in
/// its three rings. Any intact improvement qualifies. Districts do not count.
pub(crate) fn improved_types(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &super::EvalContext,
    class: Option<c6_rules::ResourceClass>,
) -> c6_core::BitMask64 {
    let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) else {
        return c6_core::BitMask64::EMPTY;
    };
    let Some(owner) = state.players().get(city.owner) else {
        return c6_core::BitMask64::EMPTY;
    };
    let board = state.board();
    let mut counted = c6_core::BitMask64::default();
    for &p in &city.territory {
        let Some(kind) = board.resource(p) else {
            continue;
        };
        let resource = rules.resource(kind);
        if class.is_none_or(|k| resource.class == k)
            && !counted.contains(kind.index())
            && board.city_owner(p) == Some(city.id)
            && board.geometry().distance(city.plot, p) <= crate::economy::CITY_WORK_RADIUS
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
    rules: &CompiledRules,
    state: &GameState,
    ctx: &super::EvalContext,
    required: Option<c6_rules::IndustryEffect>,
) -> bool {
    let Some(mode) = &rules.industry else {
        return false;
    };
    let Some(city) = ctx.city.and_then(|id| state.cities().get(id)) else {
        return false;
    };
    let b = state.board();
    city.owner == ctx.player
        && city.territory.iter().any(|&plot| {
            b.improvement(plot) == Some(mode.kind)
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot)
                    .and_then(|k| mode.effects[k.index()])
                    .is_some_and(|effect| required.is_none_or(|e| e == effect))
        })
}
