//! The operation carries a proposed location. The queue keeps the actual
//! construction account separate so an alternate request never moves it.
use super::{construction::OrderCheck, placement, sites, wonder_sites};
use crate::state::{ConstructionRequest, GameState, ProductionItem};
use c6_core::CityId;

/// Resolve against today's map. A waiting order repeats this at activation.
pub fn construction_target(
    s: &GameState,
    id: CityId,
    request: ConstructionRequest,
) -> Result<ProductionItem, &'static str> {
    let r = s.rules();
    let c = s.cities().get(id).ok_or("unknown city")?;
    let p = s.players().get(c.owner).ok_or("unknown owner")?;
    let b = s.board();
    match request {
        ConstructionRequest::Building { kind, plot } => {
            let def = r.buildings.get(kind.index()).ok_or("unknown building")?;
            let item = if c.has_building(kind) {
                ProductionItem::RepairBuilding(kind)
            } else {
                ProductionItem::Building(kind)
            };
            super::can_produce(s, id, item)?;
            // HasPrereqDistrict checks for a completed instance. The
            // independent HasPrereqDistrictAt test matches by type only.
            if plot.index() >= b.plot_count()
                || !b
                    .district(plot)
                    .and_then(|d| s.districts().get(d))
                    .is_some_and(|d| {
                        d.city == id
                            && (d.kind == def.district
                                || r.district(d.kind).replaces == Some(def.district))
                    })
            {
                return Err("invalid building location");
            }
            Ok(item)
        }
        ConstructionRequest::Wonder { kind, plot } => {
            let check = sites::wonder_check(s, c, p, kind, OrderCheck::Continuing)?;
            let def = r.wonder(kind);
            let existing = b
                .wonder_sites()
                .iter()
                .find(|site| site.city == id && site.kind == kind)
                .map(|site| site.plot);
            let repair = s.wonder_city(kind) == Some(id);
            let marker = if repair {
                c.territory
                    .iter()
                    .copied()
                    .find(|&q| b.wonder(q) == Some(kind))
            } else {
                existing
            };
            if let Some(q) = marker {
                check(q)?;
            }
            let selected = if let Some(q) = plot {
                // OnNewFrontBuilding validates an explicit location even
                // for invested work. A wonder's internal district occupies
                // its marker. GetBestWonderLocation bypasses that test.
                if q.index() >= b.plot_count() || b.has_structure(q) || s.in_park(q) {
                    return Err("invalid explicit wonder site");
                }
                wonder_sites::valid(s, c, p, def, q)?;
                q
            } else if let Some(q) = marker {
                q
            } else if b
                .geometry()
                .city_plots(c.plot)
                .any(|q| b.wonder_site(q).is_some_and(|site| site.kind == kind))
            {
                // Automatic selection stops at the existing marker. A rival
                // construction cannot be resumed or replaced by this city.
                return Err("wonder site already reserved");
            } else {
                b.geometry()
                    .city_plots(c.plot)
                    .find(|&q| {
                        q != c.plot
                            && check(q).is_ok()
                            && placement::clearing(s, p, def.feature_mask, q)
                                .is_ok_and(|clear| !clear.feature && !clear.resource)
                    })
                    .ok_or("no automatic wonder site")?
            };
            Ok(ProductionItem::Wonder {
                kind,
                plot: marker.unwrap_or(selected),
            })
        }
    }
}
