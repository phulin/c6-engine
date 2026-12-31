//! XP2 distinguishes a scalar selection from a path, even a one-element path.
use super::CommandError;
use crate::state::Player;
use c6_core::{CivicKind, TechKind};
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

fn prepare<K: Copy + Eq>(
    current: impl Iterator<Item = K>,
    selection: &ResearchSelection<K>,
    mode: ResearchMode,
    valid: impl Fn(K, bool) -> bool,
) -> Result<Option<Vec<K>>, CommandError> {
    let mut old: Vec<_> = current.collect();
    let incoming = match selection {
        ResearchSelection::Single(item) => std::slice::from_ref(item),
        ResearchSelection::Path(items) => items.as_slice(),
    };
    let array = matches!(selection, ResearchSelection::Path(_));
    if !array && matches!(mode, ResearchMode::Exclusive) && old.first() == incoming.first() {
        return Ok((old.len() > 1).then(|| incoming.to_vec()));
    }
    // A path is already a native queue. Scalar requests check ownership
    // and repeatability. Prerequisites only constrain suggested research.
    if !incoming.iter().all(|&item| valid(item, array)) {
        return Err(CommandError::Rule("research unavailable".into()));
    }
    if incoming == old {
        return Ok(None);
    }
    match mode {
        ResearchMode::Exclusive => return Ok(Some(incoming.to_vec())),
        ResearchMode::Append => {
            let mut append = incoming
                .iter()
                .filter(|k| !old.contains(k))
                .copied()
                .peekable();
            if append.peek().is_none() {
                return Ok(None);
            }
            return Ok(Some(old.iter().copied().chain(append).collect()));
        }
        ResearchMode::Prepend => match selection {
            ResearchSelection::Single(item) => {
                if old.first() == Some(item) {
                    return Ok(None);
                }
                if let Some(i) = old.iter().position(|k| k == item) {
                    old.remove(i);
                }
            }
            ResearchSelection::Path(_) => old.retain(|k| !incoming.contains(k)),
        },
    }
    Ok(Some(incoming.iter().copied().chain(old).collect()))
}

impl crate::state::GameState {
    pub(super) fn tech_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<TechKind>,
        mode: ResearchMode,
    ) -> Result<Option<Vec<TechKind>>, CommandError> {
        prepare(player.tech_queue(), selection, mode, |kind, path| {
            self.rules().techs.get(kind.index()).is_some_and(|d| {
                (path || d.repeatable || !player.has_tech(kind))
                    && (d.era != c6_rules::Era::Future || self.research().is_some())
            })
        })
    }

    pub(super) fn civic_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<CivicKind>,
        mode: ResearchMode,
    ) -> Result<Option<Vec<CivicKind>>, CommandError> {
        prepare(player.civic_queue(), selection, mode, |kind, path| {
            self.rules().civics.get(kind.index()).is_some_and(|d| {
                (path || d.repeatable || !player.has_civic(kind))
                    && (d.era != c6_rules::Era::Future || self.research().is_some())
            })
        })
    }
}
