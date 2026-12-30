//! Random Eureka and Inspiration grants draw in era and stock collection order.
use super::*;
use c6_rules::Era;

fn grant<K>(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    n: Option<u8>,
    mut choices: Vec<(Era, u16, K)>,
    apply: fn(&mut WorldMut<'_>, PlayerId, K) -> bool,
) {
    choices.sort_unstable_by_key(|c| (c.0, c.1));
    for _ in 0..n.map_or(choices.len(), usize::from).min(choices.len()) {
        let i = if n.is_some() {
            w.gameplay_rng().draw_index(choices.len())
        } else {
            0
        };
        apply(w, owner, choices.remove(i).2);
    }
}

pub(crate) fn eurekas(w: &mut WorldMut<'_>, actor: PlayerId, lo: Era, hi: Era, n: Option<u8>) {
    let p = w.state().players().get(actor).unwrap();
    let choices = w
        .rules()
        .techs
        .iter()
        .filter(|d| {
            d.has_boost
                && (lo..=hi).contains(&d.era)
                && !p.has_tech(d.kind)
                && !p.tech_boosts.contains(d.kind.index())
        })
        .map(|d| (d.era, d.collection_index, d.kind))
        .collect();
    grant(w, actor, n, choices, boost_tech);
}
pub(crate) fn inspirations(w: &mut WorldMut<'_>, actor: PlayerId, lo: Era, hi: Era, n: Option<u8>) {
    let p = w.state().players().get(actor).unwrap();
    let choices = w
        .rules()
        .civics
        .iter()
        .filter(|d| {
            d.has_boost
                && (lo..=hi).contains(&d.era)
                && !p.has_civic(d.kind)
                && !p.civic_boosts.contains(d.kind.index())
        })
        .map(|d| (d.era, d.collection_index, d.kind))
        .collect();
    grant(w, actor, n, choices, boost_civic);
}
