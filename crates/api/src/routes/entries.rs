//! Placeholder: built in phase 14 by its own task (plan tasks 7–10).

use std::sync::Arc;

use axum::Router;

use crate::state::AppState;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
}
