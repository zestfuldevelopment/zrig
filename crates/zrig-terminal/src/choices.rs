//! The choices of an approval, in the order in which every screen numbers them.

use zrig_core::offered;
use zrig_core::proto::*;

/// What can be chosen: allow, then deny, then deny and end the turn, and the narrower
/// scope first. A choice that allows and ends the turn is none of these and comes last.
/// The order follows from the request alone, so it cannot change while the request is
/// shown; an answer names the choice by its ID.
pub(crate) fn in_order(ask: &Ask) -> Vec<&ApprovalOption> {
    let mut options = offered(ask);
    options.sort_by_key(|option| {
        let kind = match (option.effect, option.ends_turn) {
            (Effect::Allow, false) => 0,
            (Effect::Deny, false) => 1,
            (Effect::Deny, true) => 2,
            (Effect::Allow, true) => 3,
        };
        let scope = match option.scope {
            Scope::Once => 0,
            Scope::Session => 1,
            Scope::Persistent => 2,
        };
        (kind, scope)
    });
    options
}
