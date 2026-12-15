//! The sanitizer's integration tests (04 M6, M9, T4.4, T4.5, T8.3, T8.7;
//! phase 09 tasks 5 to 7). Run with
//! `cargo test -p render-core --test sanitizer --locked`.

mod budget;
mod corpus;
mod differential;
mod gadgets;
mod idempotence;
