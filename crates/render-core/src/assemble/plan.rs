//! Step 8: the page's check-plan entry (01 §3.2 step 8, §8; 02 §4.3–§4.4;
//! P5; phase 12 decision G). CI's responsive checks read it from
//! `build.json` to know which checks run on the page and what the page's
//! module chain waives or exempts.

use std::collections::BTreeSet;

use model::checks::{BASELINE, is_non_waivable};
use model::effective::EffectiveManifest;
use serde_json::{Value, json};

use super::E_ASSEMBLY_WAIVER;
use crate::diag::rc_error;
use model::Diagnostic;

/// The entry, as JSON (decision G): `page`, `module` (`<id>@<version>`),
/// `requires_js`, `checks` (the baseline, then the chain's added checks
/// with their declaring module; waived ones are listed too, since the
/// report shows them as waived), `waivers` (page-wide) and `exemptions`
/// (scoped by a selector), each with its declaring module and reason.
///
/// The waivers are checked again (`E-ASSEMBLY-WAIVER`), since a snapshot's
/// manifests can be edited by hand after install: a non-waivable check,
/// a check that doesn't run on the page, or no reason.
pub(crate) fn plan(
    page_path: &str,
    effective: &EffectiveManifest,
) -> Result<String, Vec<Diagnostic>> {
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    let mut checks: Vec<Value> = Vec::new();
    for c in BASELINE {
        ids.insert(c.id);
        checks.push(json!({ "id": c.id }));
    }
    for (module, id) in &effective.checks_added {
        if ids.insert(id) {
            checks.push(json!({ "id": id, "module": module.as_str() }));
        }
    }
    let mut errors = Vec::new();
    let mut waivers = Vec::new();
    let mut exemptions = Vec::new();
    for (module, w) in &effective.waivers {
        let refuse = if is_non_waivable(&w.check) {
            Some("can't be waived")
        } else if !ids.contains(w.check.as_str()) {
            Some("doesn't run on this page")
        } else if w.reason.trim().is_empty() {
            Some("is waived without a reason")
        } else {
            None
        };
        if let Some(why) = refuse {
            errors.push(rc_error(
                E_ASSEMBLY_WAIVER,
                format!("{module} waives the check {:?}, which {why}", w.check),
            ));
            continue;
        }
        match &w.scope {
            None => waivers.push(json!({
                "check": w.check, "module": module.as_str(), "reason": w.reason,
            })),
            Some(scope) => exemptions.push(json!({
                "check": w.check, "selector": scope.selector,
                "module": module.as_str(), "reason": w.reason,
            })),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(json!({
        "page": page_path,
        "module": format!("{}@{}", effective.id, effective.version),
        "requires_js": effective.requires_js,
        "checks": checks,
        "waivers": waivers,
        "exemptions": exemptions,
    })
    .to_string())
}
