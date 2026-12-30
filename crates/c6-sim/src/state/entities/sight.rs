use super::{BitMask64, BitMask128, Player};

/// Research needed to redact resources when publishing sight.
#[derive(Clone, Copy)]
pub struct ResourceKnowledge {
    techs: BitMask128,
    civics: BitMask128,
    revealed: BitMask64,
}

/// Visibility grants apply separately to each participant's research.
#[derive(Clone, Copy)]
pub struct ResourceVisibility {
    pub(in crate::state) own: ResourceKnowledge,
    pub(in crate::state) patron: Option<ResourceKnowledge>,
}

impl ResourceVisibility {
    pub fn sees_without_patron(&self, res: &c6_rules::ResourceDef) -> bool {
        self.own.sees_resource(res)
    }

    pub fn sees_resource(&self, res: &c6_rules::ResourceDef) -> bool {
        self.own.sees_resource(res) || self.patron.is_some_and(|p| p.sees_resource(res))
    }
}

impl ResourceKnowledge {
    pub fn sees_resource(&self, res: &c6_rules::ResourceDef) -> bool {
        self.revealed.contains(res.kind.index())
            || (res
                .reveal_tech
                .is_none_or(|t| self.techs.contains(t.index()))
                && res
                    .reveal_civic
                    .is_none_or(|k| self.civics.contains(k.index())))
    }
}

impl Player {
    pub fn resource_knowledge(&self) -> ResourceKnowledge {
        ResourceKnowledge {
            techs: self.techs,
            civics: self.civics,
            revealed: self.revealed_resources,
        }
    }
}
