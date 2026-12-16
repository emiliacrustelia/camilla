//! Citations and bibliographies (spec §7.3, §7.4; B1, B4–B6; DEC-15,
//! DEC-16, DEC-23).
//!
//! - [`refs`]: the `references` part and `refs` values, checked.

pub mod refs;

pub use refs::{E_REF_MISSING, E_REF_SYNTAX, References, Uses, W_REF_UNUSED, is_ref_key};
