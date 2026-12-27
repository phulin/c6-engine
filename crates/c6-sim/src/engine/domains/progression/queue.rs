//! XP2 distinguishes a scalar selection from a path, even a one-element path.
use super::{CommandError, Simulator};
use c6_core::{BitMask128, CivicKind, TechKind};
use c6_state::Player;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchMode {
    Exclusive,
    Append,
    Prepend,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchSelection<K> {
    Single(K),
    /// Supplied in research order. An empty exclusive path clears the queue.
    Path(Vec<K>),
}

pub(in crate::engine) struct Edit<K> {
    pub items: Vec<K>,
    pub report_front: bool,
}

fn prepare<K: Copy + Eq>(
    current: impl Iterator<Item = K>,
    selection: &ResearchSelection<K>,
    mode: ResearchMode,
    civic: bool,
    mut known: BitMask128,
    index: impl Fn(K) -> usize,
    eligible: impl Fn(K, BitMask128) -> bool,
) -> Result<Option<Edit<K>>, CommandError> {
    let old: Vec<_> = current.collect();
    let incoming = match selection {
        ResearchSelection::Single(item) => std::slice::from_ref(item),
        ResearchSelection::Path(items) => items.as_slice(),
    };
    let array = matches!(selection, ResearchSelection::Path(_));
    if incoming == old {
        return Ok(None);
    }
    let mut items = Vec::new();
    match mode {
        ResearchMode::Exclusive => items.extend_from_slice(incoming),
        ResearchMode::Append => {
            items.extend_from_slice(&old);
            items.extend(incoming.iter().filter(|k| !old.contains(k)).copied());
        }
        ResearchMode::Prepend => {
            items.extend_from_slice(incoming);
            match selection {
                ResearchSelection::Single(item) => {
                    // RemoveByValue moves only the first occurrence.
                    let first = old.iter().position(|k| k == item);
                    items.extend(
                        old.iter()
                            .enumerate()
                            .filter_map(|(i, &k)| (Some(i) != first).then_some(k)),
                    );
                }
                ResearchSelection::Path(_) => {
                    items.extend(old.iter().filter(|k| !incoming.contains(k)).copied());
                }
            }
        }
    }
    if !array && items == old {
        return Ok(None);
    }
    // A grant can leave an owned item in the old tail until the front
    // completes. It must not be promoted to the active selection.
    let owned = known;
    for (pos, &item) in items.iter().enumerate() {
        if pos > 0
            && owned.contains(index(item))
            && old.contains(&item)
            && !incoming.contains(&item)
        {
            continue;
        }
        if !eligible(item, known) {
            return Err(CommandError::Rule("research path unavailable".into()));
        }
        known.insert(index(item));
    }
    // Culture::SetProgressingCivic always sends CivicChanged on array append.
    let report_front =
        items.first() != old.first() || (civic && array && mode == ResearchMode::Append);
    Ok(Some(Edit {
        items,
        report_front,
    }))
}

impl Simulator {
    pub(super) fn tech_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<TechKind>,
        mode: ResearchMode,
    ) -> Result<Option<Edit<TechKind>>, CommandError> {
        prepare(
            player.tech_queue(),
            selection,
            mode,
            false,
            player.techs,
            |item| item.index(),
            |kind, known| {
                crate::progression::can_queue_tech(&self.rules, &self.state, player, kind, known)
            },
        )
    }

    pub(super) fn civic_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<CivicKind>,
        mode: ResearchMode,
    ) -> Result<Option<Edit<CivicKind>>, CommandError> {
        prepare(
            player.civic_queue(),
            selection,
            mode,
            true,
            player.civics,
            |item| item.index(),
            |kind, known| {
                crate::progression::can_queue_civic(&self.rules, &self.state, player, kind, known)
            },
        )
    }
}
