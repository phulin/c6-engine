use super::*;

/// The production bonus pool also includes Stone, already in the base catalog.
pub(in crate::catalog) fn production_resources(
    r: &mut Ruleset,
    mine: ImprovementKind,
    camp: ImprovementKind,
    mining: TechKind,
    animal_husbandry: TechKind,
) -> [ResourceKind; 2] {
    [
        (
            "copper",
            "Copper",
            mine,
            Yields::whole(0, 0, 2, 0, 0, 0),
            mining,
            Yields::whole(0, 0, 40, 0, 0, 0),
        ),
        (
            "deer",
            "Deer",
            camp,
            Yields::whole(0, 1, 0, 0, 0, 0),
            animal_husbandry,
            Yields::whole(0, 20, 0, 0, 0, 0),
        ),
    ]
    .map(|(key, name, improvement, yields, tech, harvest)| {
        let kind = ResourceKind::new(r.resources.len() as u16);
        r.resources.push(ResourceDef {
            kind,
            key: key.into(),
            name: name.into(),
            class: ResourceClass::Bonus,
            water_improvement: None,
            sea_resource: false,
            co2_per_resource: 0,
            extraction: 0,
            amenities: 0,
            reveal_tech: None,
            reveal_civic: None,
            improvement,
            yields,
            harvest: Some(HarvestDef {
                tech,
                yields: harvest,
            }),
        });
        kind
    })
}
