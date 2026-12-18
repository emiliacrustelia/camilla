//! The full site build (02 §2.2, §2.3, §3.4; 01 §3.4, §3.6, §8; DEC-14 D5,
//! D9; 04 M8, M9, M12).
//!
//! - [`media`]: which files may be published next to a page, their type,
//!   size and dimensions, and the size limits (R6, R7, DEC-15; plan-13 C).
//! - [`tree`]: the output tree and its git blob and tree ids (02 §3.4).

pub mod codes;
pub mod media;
pub mod tree;
