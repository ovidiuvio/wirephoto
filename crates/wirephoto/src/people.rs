//! People's own libraries and storage (docs/proposal.md, 6.12 and 6.14).

use std::sync::Arc;

use crate::app::{App, Library};
use crate::http::error::ApiResult;
use crate::principal::Principal;

/// The caller's personal library, when they have one that is served and writable.
pub fn personal_library(app: &Arc<App>, p: &Principal) -> ApiResult<Option<Arc<Library>>> {
    let Some(id) = p.user.as_ref().and_then(|u| u.personal.clone()) else {
        return Ok(None);
    };
    Ok(app
        .library(&id)
        .filter(|l| p.may_write(&l.api_id) && !l.is_offline())
        .cloned())
}
