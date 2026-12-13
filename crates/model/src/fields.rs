//! Well-known entry header field names (A7, spec §7.6).

/// The well-known header fields, in spec §7.6 order. Module namespaces may
/// never use one of these names (D1), and a well-known name written as a
/// table is a type error, not a namespace (D7, as the oracle does).
pub const WELL_KNOWN_FIELDS: [&str; 13] = [
    "id",
    "module",
    "format",
    "date",
    "updated",
    "draft",
    "tags",
    "series",
    "part",
    "description",
    "image",
    "image_alt",
    "lang",
];

/// Whether `key` is a well-known header field.
pub fn is_well_known(key: &str) -> bool {
    WELL_KNOWN_FIELDS.contains(&key)
}
