use super::*;

// SUPPLY_CONVOY_BONUS_MOVEMENT uses COLLECTION_PLAYER_UNITS and the
// definition domain. It includes the source and embarked land units.
fn supplies<'a>(
    s: &'a GameState,
    u: &Unit,
    view: NavView,
) -> impl Iterator<Item = (PlotId, bool)> + 'a {
    let r = s.rules();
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
                && observer.is_none_or(|p| crate::visibility::sees_unit(s, p, source)))
            .then_some((
                source.plot,
                id == other || escort.is_some() && source.escort == escort,
            ))
        })
}

pub(in crate::movement) fn supplied(s: &GameState, u: &Unit, plot: PlotId, view: NavView) -> bool {
    supplies(s, u, view).any(|(p, linked)| {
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
const COMANDANTE: u8 = 4;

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
    state: &'a GameState,
    u: &'a Unit,
    view: NavView,
) -> impl Iterator<Item = Source> + 'a {
    std::iter::once(u)
        .chain(
            crate::movement::escorts::members(state, u, view)
                .filter(move |&id| id != u.id)
                .filter_map(move |id| state.units().get(id)),
        )
        .enumerate()
        .flat_map(move |(index, m)| {
            crate::progression::great_people::military::commanders(
                state,
                m,
                view.observer(),
                crate::progression::great_people::military::Bonus::Movement,
            )
            .map(move |(plot, linked, comandante)| Source {
                member: index,
                origin: (!linked).then_some(plot),
                radius: 2,
                bonus: if comandante { COMANDANTE } else { COMMAND },
            })
            .chain(
                crate::progression::religion::guru::observed_sources(state, m, view.observer())
                    .map(move |source| Source {
                        member: index,
                        origin: source,
                        radius: 1,
                        bonus: COMMAND,
                    }),
            )
            .chain(supplies(state, m, view).map(move |(plot, linked)| Source {
                member: index,
                origin: (!linked).then_some(plot),
                radius: 1,
                bonus: SUPPLY,
            }))
        })
}
