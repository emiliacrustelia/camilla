//! The editor service (01 §1.1, §6; 04 M1–M4, M8, T1.5, T5.5; phase 14):
//! the loopback HTTP API with its session and ingress lockdown, the
//! long-poll change feed, the preview capability route, the single-instance
//! lock, and log and process hygiene.

pub mod audit;
pub mod bind;
pub mod changes;
pub mod code;
#[cfg(feature = "dev-pages")]
pub mod dev_pages;

// The dev page is for tests only (phase 15 decision G; security review
// finding 3): a release build with it, `--all-features` included, doesn't
// compile. CI's preview-e2e job builds it in debug.
#[cfg(all(feature = "dev-pages", not(debug_assertions)))]
compile_error!("the `dev-pages` feature is test-only: build it without --release");
pub mod deleted;
pub mod doctor;
pub mod error;
pub mod guard;
pub mod ids;
pub mod instance;
pub mod live;
pub mod platform;
pub mod redact;
pub mod routes;
pub mod serve;
pub mod session;
pub mod state;
pub mod ui;
pub mod workspace;
