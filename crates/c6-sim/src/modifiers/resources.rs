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
