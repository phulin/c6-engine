//! XP2 distinguishes a scalar selection from a path, even a one-element path.
use super::{CommandError, Simulator};
use crate::state::Player;
use c6_core::{CivicKind, TechKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchMode {
    Exclusive,
    Append,
    Prepend,
    /// CultureAi pushes a single choice even when it duplicates a queued
    /// one. The report identifies the tree before any chained grants.
    CivicCompletion {
        report: usize,
    },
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
        ResearchMode::CivicCompletion { .. } => {
            return Err(CommandError::Rule("expected civic completion".into()));
        }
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

impl Simulator {
    pub(super) fn tech_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<TechKind>,
        mode: ResearchMode,
    ) -> Result<Option<Vec<TechKind>>, CommandError> {
        prepare(player.tech_queue(), selection, mode, |kind, path| {
            self.state.rules().techs.get(kind.index()).is_some_and(|d| {
                (path || d.repeatable || !player.has_tech(kind))
                    && (d.era != c6_rules::Era::Future || self.state.research().is_some())
            })
        })
    }

    pub(super) fn civic_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<CivicKind>,
        mode: ResearchMode,
    ) -> Result<Option<Vec<CivicKind>>, CommandError> {
        if let ResearchMode::CivicCompletion { report } = mode {
            let Some(signal) = player.research_reports.get(report) else {
                return Err(CommandError::Rule("missing discovery".into()));
            };
            let ResearchSelection::Single(item) = *selection else {
                return Err(CommandError::Rule("expected a single civic".into()));
            };
            if !matches!(
                signal.completion,
                crate::state::reports::ResearchCompletion::Civic { .. }
            ) || player.current_civic.is_none()
                || !self
                    .state
                    .rules()
                    .civics
                    .get(item.index())
                    .is_some_and(|d| {
                        self.state
                            .civic_node(d)
                            .available(signal.known, d.repeatable)
                            && (d.era != c6_rules::Era::Future || self.state.research().is_some())
                    })
            {
                return Err(CommandError::Rule("civic unavailable at discovery".into()));
            }
            return Ok(Some(player.civic_queue().chain([item]).collect()));
        }
        prepare(player.civic_queue(), selection, mode, |kind, path| {
            self.state
                .rules()
                .civics
                .get(kind.index())
                .is_some_and(|d| {
                    (path || d.repeatable || !player.has_civic(kind))
                        && (d.era != c6_rules::Era::Future || self.state.research().is_some())
                })
        })
    }
}
