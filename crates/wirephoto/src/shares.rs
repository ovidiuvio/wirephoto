//! Shares (docs/proposal.md, 6.7): access to a collection or a folder for someone else.

use std::collections::HashSet;

use crate::app::App;
use crate::principal::Principal;

/// What a member of a share may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Viewer,
    Contributor,
    Editor,
}

/// The caller's role on a collection through a share of it (or of a set holding it).
pub fn role_for(
    _app: &App,
    _p: &Principal,
    _collection: &str,
    _parent: Option<&str>,
) -> Option<Role> {
    None
}

/// Collections and folders that are shared.
pub fn shared_targets(_app: &App) -> anyhow::Result<HashSet<String>> {
    Ok(HashSet::new())
}
