//! Effects that depend on the resource catalog or the state of the host city.
use super::*;

pub(super) fn install(r: &mut Ruleset, ids: StockIds) {
    r.buildings[ids.monument.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::CityLoyalty { min: 100, max: 100 },
            op: ModifierOp::AddYields(Yields::whole(0, 0, 0, 0, 1, 0)),
        });
    let grain = ["wheat", "rice", "maize"]
        .into_iter()
        .map(|key| {
            Predicate::PlotResource(
                r.resources
                    .iter()
                    .find(|res| res.key == key)
                    .expect("stock grain")
                    .kind,
            )
        })
        .collect();
    r.buildings[ids.water_mill.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::YieldFlat,
            predicate: Predicate::Any(grain),
            op: ModifierOp::AddYields(Yields::whole(1, 0, 0, 0, 0, 0)),
        });
}
