//! Trade and diplomatic choices available to the observing player.
use super::PlayerView;
use c6_core::PlayerId;
use c6_sim::{diplomacy, economy};

impl<'a> PlayerView<'a> {
    pub fn luxury_supply(
        &self,
        resource: c6_core::ResourceKind,
    ) -> Option<economy::luxuries::Supply> {
        economy::luxuries::supply(self.rules, self.state, self.player, resource)
    }

    /// Negotiated peace starts with cession of every occupied city. Either
    /// side may propose returning specific cities instead.
    pub fn peace_terms(&self, other: PlayerId) -> Option<c6_state::diplomacy::Terms> {
        diplomacy::conquest::peace_terms(self.state, self.actor, other)
    }

    pub fn iter_deals(&self) -> impl Iterator<Item = &'a c6_state::diplomacy::Deal> + '_ {
        self.state
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(self.actor).is_some())
    }

    pub fn can_declare_war(&self, target: PlayerId) -> bool {
        self.can_declare_war_with_cause(target, c6_state::diplomacy::WarCause::Surprise)
            || self.can_declare_war_with_cause(target, c6_state::diplomacy::WarCause::Formal)
    }
    pub fn can_declare_war_with_cause(
        &self,
        target: PlayerId,
        cause: c6_state::diplomacy::WarCause,
    ) -> bool {
        diplomacy::can_declare_war_with_cause(
            self.rules,
            self.stock_ids,
            self.state,
            self.actor,
            target,
            cause,
        )
    }
    pub fn war_choices(
        &self,
        target: PlayerId,
    ) -> impl Iterator<Item = c6_state::diplomacy::WarCause> + '_ {
        c6_state::diplomacy::WarCause::DECLARATIONS
            .into_iter()
            .filter(move |&cause| self.can_declare_war_with_cause(target, cause))
    }
    pub fn can_denounce(&self, target: PlayerId) -> bool {
        diplomacy::statements::can_denounce(self.state, self.actor, target)
    }
    /// The observer's own record of incidents and answers from this partner.
    pub fn promise_status(
        &self,
        other: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    ) -> Option<c6_state::diplomacy::PromiseStatus> {
        self.has_met(other)
            .then(|| self.state.diplomacy().promise(self.actor, other, kind))
    }
    /// Answers already given by the observer. Incursions recorded by the
    /// other party remain private.
    pub fn promise_made_to(
        &self,
        other: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    ) -> Option<c6_state::diplomacy::Promise> {
        self.relation(other)?;
        self.state
            .diplomacy()
            .promise(other, self.actor, kind)
            .promise
    }
    pub fn can_request_promise(
        &self,
        target: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    ) -> bool {
        diplomacy::statements::can_request_kind(self.state, self.actor, target, kind)
    }
    pub fn can_answer_promise(
        &self,
        requester: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
    ) -> bool {
        diplomacy::statements::can_answer_kind(self.state, self.actor, requester, kind)
    }
    pub fn can_request_conversion_promise(&self, target: PlayerId) -> bool {
        diplomacy::statements::can_request(self.state, self.actor, target)
    }
    pub fn can_answer_conversion_promise(&self, requester: PlayerId) -> bool {
        diplomacy::statements::can_answer(self.state, self.actor, requester)
    }
}
