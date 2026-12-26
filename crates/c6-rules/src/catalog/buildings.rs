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
    let lighthouse = &mut r.buildings[ids.lighthouse.index()];
    lighthouse.trade_route_blocker = Some(ids.market);
    lighthouse.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::Housing,
        predicate: Predicate::OnOrAdjacentToCoast,
        op: ModifierOp::Add(2),
    });
    let coast = Predicate::Terrain(Terrain::Coast);
    for (key, predicate, yields) in [
        ("lighthouse", coast.clone(), Yields::whole(1, 0, 0, 0, 0, 0)),
        (
            "shipyard",
            Predicate::All(vec![coast.clone(), Predicate::HasNotImproved]),
            Yields::whole(0, 1, 0, 0, 0, 0),
        ),
        ("seaport", coast, Yields::whole(0, 0, 2, 0, 0, 0)),
    ] {
        let def = r
            .buildings
            .iter_mut()
            .find(|b| b.key == key)
            .expect("harbor building");
        def.modifiers.push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::YieldFlat,
            predicate,
            op: ModifierOp::AddYields(yields),
        });
    }
    let electricity = r
        .techs
        .iter()
        .find(|t| t.key == "electricity")
        .expect("Electricity")
        .kind;
    r.buildings
        .iter_mut()
        .find(|b| b.key == "electronics_factory")
        .expect("Electronics Factory")
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::HasTech(electricity),
            op: ModifierOp::AddYields(Yields::whole(0, 0, 0, 0, 4, 0)),
        });
}
