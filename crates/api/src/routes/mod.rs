//! The router (01 §6.1, §6.4; phase 14 tasks 5–11). Every route sits
//! behind [`crate::guard::guard`]. Each area keeps its routes in its own
//! module's `routes()`.

pub mod assets;
pub mod cap;
pub mod entries;
pub mod modules;
pub mod places;
pub mod preview;
mod service;

use std::sync::Arc;

use axum::Router;
use axum::middleware::from_fn_with_state;
use axum::routing::get;

use crate::error::ApiError;
use crate::guard::guard;
use crate::state::AppState;
use crate::ui;

/// The whole service.
pub fn router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        .merge(service::routes())
        .merge(entries::routes())
        .merge(places::routes())
        .merge(assets::routes())
        .merge(modules::routes())
        .merge(preview::routes())
        .fallback(|| async { ApiError::not_found("no such endpoint") });
    let app = Router::new()
        .nest("/api/v1", api)
        .merge(cap::routes())
        .route("/", get(ui::index))
        .route("/boot", get(ui::boot_page))
        .route(crate::guard::WORKER_SCRIPT, get(ui::worker))
        .route("/ui/{*path}", get(ui::asset));
    #[cfg(feature = "dev-pages")]
    let app = app.merge(crate::dev_pages::routes());
    app.fallback(|| async { ApiError::not_found("no such page") })
        .layer(from_fn_with_state(Arc::clone(&state), guard))
        .with_state(state)
}
