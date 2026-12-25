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

/// The header fields of spec §7.6 that the site layer checks, not the
/// annotation layer (DEC-35): the addresses an entry had while it was live,
/// and the entry that moved away from its address. To the annotation layer
/// and the reference checker they are free-form keys. Module namespaces may
/// not use these names either (D1).
pub const SITE_FIELDS: [&str; 2] = ["aliases", "moved_post"];

/// Whether `key` is one of the [`SITE_FIELDS`].
pub fn is_site_field(key: &str) -> bool {
    SITE_FIELDS.contains(&key)
}

/// Whether `key` is a well-known header field.
pub fn is_well_known(key: &str) -> bool {
    WELL_KNOWN_FIELDS.contains(&key)
}
