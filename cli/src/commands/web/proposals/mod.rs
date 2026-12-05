//! Assistant settings proposals, saved only on the user's click through `apply_edit`. Secret
//! values never pass through the assistant or the store (docs/design/assistant-chat.md).

mod check;
mod plan;
mod save;
mod store;
#[cfg(test)]
mod tests;
mod types;

pub use plan::create;
pub use save::ops_for_save;
pub use store::{claim, get, set_status};
pub use types::{AskInput, ChangeView, Proposal, ProposalRequest, Status};
