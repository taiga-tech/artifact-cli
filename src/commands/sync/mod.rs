//! Moving whole file sets between a local project and an artifact.
pub(super) mod declare;
mod diff;
pub(super) mod payload;
pub(super) mod publish;
mod rollback;
#[cfg(test)]
mod tests;
pub(super) mod typed;
pub(super) mod watch;

pub(super) use diff::diff;
pub(super) use rollback::rollback;
