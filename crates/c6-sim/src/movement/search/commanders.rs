use super::*;
pub(in crate::movement) fn commanders<'a>(
    r: &'a CompiledRules,
    state: &'a GameState,
    u: &'a Unit,
    view: NavView,
) -> impl Iterator<Item = (usize, Option<PlotId>, u32)> + 'a {
    std::iter::once(u)
        .chain(
            crate::movement::escorts::members(r, state, u, view)
                .filter(move |&id| id != u.id)
                .filter_map(move |id| state.units().get(id)),
        )
        .enumerate()
        .flat_map(move |(index, m)| {
            crate::progression::great_people::military::commanders(r, state, m, view.observer())
                .map(move |(plot, linked)| (index, (!linked).then_some(plot), 2))
                .chain(
                    crate::progression::religion::guru::sources(r, state, m)
                        .filter(move |source| {
                            source.is_none_or(|p| {
                                view.observer().is_none_or(|viewer| {
                                    state
                                        .players()
                                        .get(viewer)
                                        .is_some_and(|player| player.visible.contains(p.index()))
                                })
                            })
                        })
                        .map(move |source| (index, source, 1)),
                )
        })
}
