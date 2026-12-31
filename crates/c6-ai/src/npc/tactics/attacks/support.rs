//! A lone support unit is a military target in Targets, even though
//! elimination on entry uses movement and costs no attack.
use super::*;

pub(super) fn is_support(v: &PlayerView<'_>, kind: c6_core::UnitKind) -> bool {
    let d = v.rules().unit(kind);
    d.formation == c6_rules::FormationClass::Support && !d.is_combat()
}
