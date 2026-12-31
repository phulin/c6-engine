//! NaturalWonderGenerator scores all eligible anchors before placing
//! the first wonder. Only the highest ranked anchor is rechecked.
mod footprint;
use crate::WorldMut;
use c6_core::{Direction, EntityId, NaturalWonderKind, PlotId};
use c6_rules::{Feature, Terrain, natural::Footprint};
use footprint::Sites;

pub(super) fn place(w: &mut WorldMut<'_>, bases: &[Terrain]) -> Result<(), crate::TeamMatchError> {
    let r = w.rules();
    let b = w.state().board();
    let n = b.plot_count();
    // Custom dimensions have no Maps row. Retain the existing custom counts.
    let count = w.state().climate().map_size.map_or_else(
        || {
            if n >= 3000 {
                5
            } else if n >= 900 {
                2
            } else {
                1
            }
        },
        |size| usize::from(super::MapSettings::stock(size).natural_wonders),
    );
    let ice = footprint::ice_exclusion(b);
    let cache: Vec<_> = (0..n)
        .map(|i| footprint::Facts::read(b, bases, PlotId::from_index(i), false))
        .collect();
    let mut placed = Vec::new();
    let sites = Sites {
        board: b,
        bases,
        placed: &placed,
        ice: &ice,
        cache: Some(&cache),
    };
    let mut choices = Vec::new();
    for (i, def) in r.natural_wonders.iter().enumerate() {
        if !r
            .content
            .natural_wonder_enabled(NaturalWonderKind::new(i as u16))
        {
            continue;
        }
        let mut plots = Vec::new();
        for p in (0..n).map(PlotId::from_index) {
            if sites.footprint(p, &def.site)?.is_some() {
                plots.push((p, 0));
            }
        }
        if !plots.is_empty() {
            choices.push(((i, plots), 0));
        }
    }
    choices.sort_unstable_by_key(|((i, _), _)| r.natural_wonders[*i].site.order);
    for (_, roll) in &mut choices {
        *roll = w.draw_map(100) as i32;
    }
    super::rank(&mut choices);
    let mut anchors = Vec::new();
    for ((i, mut plots), _) in choices {
        if anchors.len() == count {
            break;
        }
        for (p, score) in &mut plots {
            let g = w.state().board().geometry();
            let distance = anchors
                .iter()
                .map(|&q| g.distance(*p, q))
                .min()
                .unwrap_or(1_000_000) as i32;
            *score = if distance <= 10 {
                distance * 100
            } else {
                990 + distance
            };
            *score += w.draw_map(100) as i32;
        }
        super::rank(&mut plots);
        let p = plots[0].0;
        let site = &r.natural_wonders[i].site;
        let sites = Sites {
            board: w.state().board(),
            bases,
            placed: &placed,
            ice: &ice,
            cache: None,
        };
        // The script charges the quota when the single anchor passes,
        // even if a previous placement now blocks all orientations.
        if !sites.admits_anchor(p, site) {
            continue;
        }
        anchors.push(p);
        let Some(tiles) = sites.placement(p, site)? else {
            continue;
        };
        for &q in &tiles[..site.shape.tiles()] {
            placed.push(q);
            if matches!(
                site.shape,
                Footprint::EastPair
                    | Footprint::Dover
                    | Footprint::Fjord
                    | Footprint::Line
                    | Footprint::Elbow
                    | Footprint::Causeway
                    | Footprint::Paititi
            ) {
                for d in Direction::ALL {
                    let b = w.state().board();
                    if b.geometry()
                        .neighbor(q, d)
                        .is_some_and(|x| b.terrain(x).is_water())
                    {
                        w.set_cliff(q, d);
                    }
                }
            }
            let t = w.state().board().terrain(q);
            if !matches!(w.state().board().feature(q), Feature::Lake | Feature::None) {
                w.set_feature(q, Feature::None);
            }
            if site.lake {
                w.set_terrain(q, Terrain::Coast, false);
                w.set_feature(q, Feature::Lake);
            } else if t == Terrain::Mountain || w.state().board().is_hills(q) {
                w.set_terrain(q, bases[q.index()], false);
            }
            w.set_natural_wonder(q, NaturalWonderKind::new(i as u16));
            if site.eruption.is_some() {
                w.set_feature(q, Feature::Volcano);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
