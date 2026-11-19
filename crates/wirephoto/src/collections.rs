//! Albums, smart albums and sets (docs/proposal.md, 4 and 6.2).

use std::sync::Arc;

use crate::app::App;
use crate::db::EntryRow;
use crate::http::error::{ApiError, ApiResult};
use crate::principal::Principal;

/// The folder uploads into an album land in.
pub fn landing(_app: &Arc<App>, _p: &Principal, _collection: &str) -> ApiResult<EntryRow> {
    Err(ApiError::not_found())
}
