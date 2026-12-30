use super::*;

// SUPPLY_CONVOY_BONUS_MOVEMENT uses COLLECTION_PLAYER_UNITS and the
// definition domain. It includes the source and embarked land units.
fn supplies<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &Unit,
    view: NavView,
) -> impl Iterator<Item = (PlotId, bool)> + 'a {
    let (id, escort, owner) = (u.id, u.escort, u.owner);
    let observer = view
        .observer()
        .filter(|&o| o != owner)
        .and_then(|o| s.players().get(o));
    s.players()
        .get(owner)
        .filter(|_| r.unit(u.kind).domain == c6_rules::Domain::Land)
        .into_iter()
        .flat_map(|p| p.units.iter())
        .filter_map(move |&other| {
            let source = s.units().get(other)?;
            (r.unit(source.kind).flags.grants_land_movement
                && source.hp > 0
                && observer.is_none_or(|p| crate::visibility::sees_unit(r, s, p, source)))
            .then_some((
                source.plot,
                id == other || escort.is_some() && source.escort == escort,
            ))
        })
}

pub(in crate::movement) fn supplied(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    plot: PlotId,
    view: NavView,
) -> bool {
    supplies(r, s, u, view).any(|(p, linked)| {
        s.board().geometry().distance(p, plot) <= 1
            || linked && s.units().get(u.id).is_some_and(|live| live.plot != plot)
    })
}

// SubjectStackLimit is per modifier. A commander and a convoy can both
// affect a unit, but two convoys still grant just one movement point.
pub(super) struct Source {
    member: usize,
    origin: Option<PlotId>,
    radius: u32,
    bonus: u8,
}

const COMMAND: u8 = 1;
const SUPPLY: u8 = 2;

pub(super) fn bonuses(
    sources: &[Source],
    at: impl Fn(&Source) -> bool,
) -> [u8; crate::movement::profile::CAPACITY] {
    let mut masks = [0u8; crate::movement::profile::CAPACITY];
    for source in sources.iter().filter(|s| at(s)) {
        masks[source.member] |= source.bonus;
    }
    masks.map(|mask| mask.count_ones() as u8)
}

impl Query<'_> {
    pub(super) fn bonuses_at(&self, plot: PlotId) -> [u8; crate::movement::profile::CAPACITY] {
        if self.commanders.is_empty() {
            return Default::default();
        }
        bonuses(&self.commanders, |s| {
            s.origin
                .is_none_or(|p| self.geom.distance(p, plot) <= s.radius)
        })
    }
}

pub(super) fn commanders<'a>(
    r: &'a CompiledRules,
    state: &'a GameState,
    u: &'a Unit,
    view: NavView,
) -> impl Iterator<Item = Source> + 'a {
    std::iter::once(u)
        .chain(
            crate::movement::escorts::members(r, state, u, view)
                .filter(move |&id| id != u.id)
                .filter_map(move |id| state.units().get(id)),
        )
        .enumerate()
        .flat_map(move |(index, m)| {
            crate::progression::great_people::military::commanders(r, state, m, view.observer())
                .map(move |(plot, linked)| Source {
                    member: index,
                    origin: (!linked).then_some(plot),
                    radius: 2,
                    bonus: COMMAND,
                })
                .chain(
                    crate::progression::religion::guru::observed_sources(
                        r,
                        state,
                        m,
                        view.observer(),
                    )
                    .map(move |source| Source {
                        member: index,
                        origin: source,
                        radius: 1,
                        bonus: COMMAND,
                    }),
                )
                .chain(
                    supplies(r, state, m, view).map(move |(plot, linked)| Source {
                        member: index,
                        origin: (!linked).then_some(plot),
                        radius: 1,
                        bonus: SUPPLY,
                    }),
                )
        })
}
