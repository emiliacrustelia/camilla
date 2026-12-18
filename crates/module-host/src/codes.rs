//! Diagnostic codes the module host reports (phase 07 decision E,
//! approved 2026-12-14). Every one is an error.

/// A module call ran past `limits.deadline-ms` (01 §4.3, 04 M9).
pub const E_BUDGET_DEADLINE: &str = "E-BUDGET-DEADLINE";
/// A linear memory hit the 256 MiB cap (01 §4.3; DEC-16, S04).
pub const E_BUDGET_MEMORY: &str = "E-BUDGET-MEMORY";
/// More than [`crate::limits::MAX_RETURN_BYTES`] went back to a module in
/// one top-level call (04 M9).
pub const E_BUDGET_RETURN: &str = "E-BUDGET-RETURN";
/// A build ran past its time limit (04 M9).
pub const E_BUDGET_BUILD: &str = "E-BUDGET-BUILD";
/// A module's output passed a cap at the render boundary: `main`, an aux
/// file, their number or their total (01 §4.3, 04 M9; plan-13 G).
pub const E_BUDGET: &str = "E-BUDGET";
/// render-core's notice that a module frame reported more than
/// [`crate::limits::MAX_MODULE_DIAGNOSTICS`] diagnostics (DEC-20 D2,
/// decision C); the host uses it too for diagnostics a module returns.
pub const E_MODULE_DIAGNOSTIC: &str = "E-MODULE-DIAGNOSTIC";
/// render-core's code for a snapshot or delta it refuses; the host uses it
/// too for a delta past the kept-delta cap
/// ([`crate::limits::MAX_KEPT_DELTAS`], 04 M9; phase 08 decision H).
pub const E_SNAPSHOT: &str = "E-SNAPSHOT";
/// A module or render-core trapped (01 §4.3 "Crash").
pub const E_MODULE_TRAP: &str = "E-MODULE-TRAP";
/// A call the host makes on a module's behalf, such as `describe()` at
/// install, was refused because the call pool's queue was full, or the
/// host was busy when called from a pool worker; nothing ran and nothing
/// trapped, so the caller may try again (04 M9, DEC-22; PR #20
/// proposal 19, approved 2026-12-14).
pub const E_HOST_BUSY: &str = "E-HOST-BUSY";
/// A call would make the chain deeper than 8 (01 §4.4 rule 4).
pub const E_MODULE_DEPTH: &str = "E-MODULE-DEPTH";
/// `parent.*` was called by a root module (01 §4.2).
pub const E_MODULE_NO_PARENT: &str = "E-MODULE-NO-PARENT";
/// The parent chain is broken: a missing parent, an unmet version range,
/// a cycle, or more than 8 modules (01 §2.4).
pub const E_MODULE_CHAIN: &str = "E-MODULE-CHAIN";
/// The component imports something outside its declared capabilities, or
/// an interface no module may import (01 §4.2, 04 T4.7).
pub const E_MODULE_IMPORTS: &str = "E-MODULE-IMPORTS";
/// The renderer can't be turned into browser glue: jco refuses it, or its
/// output isn't what the preview worker loads (01 §1.3, §2.2 "transpile
/// for the browser"; phase 15 decision D, a PROPOSAL until approved).
pub const E_MODULE_TRANSPILE: &str = "E-MODULE-TRANSPILE";
/// `describe()` differs from the package's `schema.json` (01 §2.1).
pub const E_MODULE_SCHEMA: &str = "E-MODULE-SCHEMA";
/// A package's sha256 doesn't match the registry or the site lock
/// (04 M11: re-checked at every load).
pub const E_MODULE_HASH: &str = "E-MODULE-HASH";
/// Uninstall refused: entries still use the module (01 §2.5).
pub const E_MODULE_IN_USE: &str = "E-MODULE-IN-USE";
/// The site lock names a module that is missing or differs from the
/// installed one; the editor shows an install prompt with the hash and
/// source (D8, 04 M11, T12.4).
pub const E_MODULE_LOCK: &str = "E-MODULE-LOCK";
/// A `.sitemod` is malformed: an unsafe or unknown path, a symlink, too
/// many or too large files, or a `browser/` folder (01 §2.1, 04 M8).
pub const E_PACKAGE: &str = "E-PACKAGE";
/// An aux file name that isn't one segment ending in `.xml`, `.json` or
/// `.txt`, or is a reserved host name (01 §2.6, 04 M8).
pub const E_AUX_NAME: &str = "E-AUX-NAME";
