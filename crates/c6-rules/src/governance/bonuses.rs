//! Policy effects that reference resource and building IDs resolved during compilation.
use crate::*;

pub(super) fn attach(r: &mut Ruleset) {
    for (card, resources) in [
        ("equestrian_orders", ["horses", "iron"]),
        ("drill_manuals", ["niter", "coal"]),
        ("resource_management", ["aluminum", "oil"]),
    ] {
        let deposits = resources.map(|key| {
            Predicate::PlotResource(
                r.resources
                    .iter()
                    .find(|d| d.key == key)
                    .expect("strategic deposit")
                    .kind,
            )
        });
        let policy = r
            .policies
            .iter_mut()
            .find(|p| p.key == card)
            .expect("extraction policy");
        policy.modifiers.push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::ResourceExtraction,
            predicate: Predicate::Any(deposits.into()),
            op: ModifierOp::Add(1),
        });
    }
    let space_sites = ["military_academy", "seaport"]
        .map(|key| Predicate::HasBuilding(r.buildings.iter().find(|b| b.key == key).unwrap().kind));
    let integrated = r
        .policies
        .iter_mut()
        .find(|p| p.key == "integrated_space_cell")
        .unwrap();
    integrated.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::SpaceProductionPercent,
        predicate: Predicate::Any(space_sites.into()),
        op: ModifierOp::AddPercent(15),
    });
}
