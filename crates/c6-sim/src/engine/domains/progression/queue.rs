//! XP2 distinguishes a scalar selection from a path, even a one-element path.
use super::{CommandError, Simulator};
use crate::state::Player;
use c6_core::{BitMask128, CivicKind, TechKind};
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
    mut known: BitMask128,
    index: impl Fn(K) -> usize,
    eligible: impl Fn(K, BitMask128) -> bool,
) -> Result<Option<Vec<K>>, CommandError> {
    let old: Vec<_> = current.collect();
    let incoming = match selection {
        ResearchSelection::Single(item) => std::slice::from_ref(item),
        ResearchSelection::Path(items) => items.as_slice(),
    };
    let array = matches!(selection, ResearchSelection::Path(_));
    if incoming == old && !matches!(mode, ResearchMode::CivicCompletion { .. }) {
        return Ok(None);
    }
    let mut items = Vec::new();
    match mode {
        ResearchMode::CivicCompletion { .. } => {
            return Err(CommandError::Rule("expected civic completion".into()));
        }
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
    Ok(Some(items))
}

impl Simulator {
    pub(super) fn tech_edit(
        &self,
        player: &Player,
        selection: &ResearchSelection<TechKind>,
        mode: ResearchMode,
    ) -> Result<Option<Vec<TechKind>>, CommandError> {
        if let (ResearchSelection::Single(k), ResearchMode::Exclusive) = (selection, mode) {
            let def = self
                .state
                .rules()
                .techs
                .get(k.index())
                .ok_or_else(|| CommandError::Rule("unknown tech".into()))?;
            if player.has_tech(*k) && !def.repeatable
                || def.era == c6_rules::Era::Future && self.state.research().is_none()
            {
                return Err(CommandError::Rule("unavailable tech".into()));
            }
            return Ok((!player.tech_queue().eq([*k])).then(|| vec![*k]));
        }
        prepare(
            player.tech_queue(),
            selection,
            mode,
            player.techs,
            |item| item.index(),
            |kind, known| {
                crate::progression::can_queue_tech(
                    self.state.rules(),
                    &self.state,
                    player,
                    kind,
                    known,
                )
            },
        )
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
        if let (ResearchSelection::Single(k), ResearchMode::Exclusive) = (selection, mode) {
            let def = self
                .state
                .rules()
                .civics
                .get(k.index())
                .ok_or_else(|| CommandError::Rule("unknown civic".into()))?;
            if player.has_civic(*k) && !def.repeatable
                || def.era == c6_rules::Era::Future && self.state.research().is_none()
            {
                return Err(CommandError::Rule("unavailable civic".into()));
            }
            return Ok((!player.civic_queue().eq([*k])).then(|| vec![*k]));
        }
        prepare(
            player.civic_queue(),
            selection,
            mode,
            player.civics,
            |item| item.index(),
            |kind, known| {
                crate::progression::can_queue_civic(
                    self.state.rules(),
                    &self.state,
                    player,
                    kind,
                    known,
                )
            },
        )
    }
}
