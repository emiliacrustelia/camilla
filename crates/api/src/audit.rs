//! The audit log (04 T1.5; phase 14 plan decision J, L8): one create-only
//! object per event, `state/audit/<ulid>.json`, written with
//! `If-None-Match` and never changed or deleted by the editor. `Store` has
//! no append, so this is how the log stays append-only.
//!
//! Phase 14 records module install and delete and logout; publish, setup
//! and permission events come with their phases. Records hold ids, names
//! and versions, never tokens or entry text (04 M2).

use serde_json::{Value, json};
use store::{Key, Precondition, Store};

/// Records `event` with `fields`. A failure is logged, not returned: the
/// action it records has already happened.
pub async fn record(store: &dyn Store, event: &str, fields: Value) {
    let result = async {
        let id = crate::ids::mint()?;
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let key = Key::parse(&format!("state/audit/{}.json", id.as_str()))
            .map_err(std::io::Error::other)?;
        let mut body = json!({ "event": event, "at-unix-ms": at.to_string() });
        if let (Value::Object(b), Value::Object(f)) = (&mut body, fields) {
            b.extend(f);
        }
        let bytes = serde_json::to_vec_pretty(&body).map_err(std::io::Error::other)?;
        store
            .put(&key, bytes.into(), Precondition::IfNoneMatch)
            .await
            .map_err(std::io::Error::other)?;
        Ok::<_, std::io::Error>(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(event, error = %e, "the audit record couldn't be written");
    }
}
