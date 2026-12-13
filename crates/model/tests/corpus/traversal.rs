//! Traversal corpus for 04 M8 (T4.2, T5.3; phase 05 task 4): POSIX and
//! Windows-style strings that every path check must refuse, each tagged with
//! the `PathError::class()` it must fail with, plus strings that must pass.
//!
//! Shared by `model` (`SafePath`) and `store` (`Key`, `LocalFs`) tests through
//! `#[path = …] mod corpus;`, so both layers refuse exactly the same inputs.
//! Case-fold collisions depend on a directory's contents, so they are tested
//! in `store` against a real directory.

#![allow(dead_code)]

/// Every class of `PathError`. A test checks that each one has cases.
pub const CLASSES: &[&str] = &[
    "empty",
    "too-long",
    "not-nfc",
    "absolute",
    "colon",
    "backslash",
    "empty-segment",
    "dot-segment",
    "control-char",
    "forbidden-char",
    "ignorable-char",
    "git-dir",
    "reserved-name",
    "trailing-dot-or-space",
];

const REFUSED: &[(&str, &str)] = &[
    ("empty", ""),
    // Absolute, POSIX and Windows (UNC included).
    ("absolute", "/etc/passwd"),
    ("absolute", "/"),
    ("absolute", "//network/share"),
    ("absolute", "\\\\server\\share\\x"),
    ("absolute", "\\Windows\\System32"),
    // Drive letters and NTFS alternate data streams.
    ("colon", "C:"),
    ("colon", "c:/windows/win.ini"),
    ("colon", "C:\\Windows"),
    ("colon", "C:secret.txt"),
    ("colon", "a:stream"),
    ("colon", "file.txt::$DATA"),
    ("colon", "dir/x:y"),
    // Windows separators.
    ("backslash", "..\\..\\secret"),
    ("backslash", "a\\b"),
    ("backslash", "workspace\\..\\x"),
    // Traversal segments.
    ("dot-segment", ".."),
    ("dot-segment", "../x"),
    ("dot-segment", "a/../../b"),
    ("dot-segment", "a/.."),
    ("dot-segment", "."),
    ("dot-segment", "./a"),
    ("dot-segment", "a/./b"),
    ("empty-segment", "a//b"),
    ("empty-segment", "a/"),
    ("empty-segment", "a/b/"),
    // NFD and other non-NFC forms (macOS uploads, clones from HFS+).
    ("not-nfc", "cafe\u{301}.md"),
    ("not-nfc", "\u{212B}ngstrom"),
    ("not-nfc", "n\u{303}o/x"),
    ("not-nfc", "a/\u{1100}\u{1161}"),
    // Control characters (C0, DEL, C1).
    ("control-char", "a\u{0}b"),
    ("control-char", "line\nbreak"),
    ("control-char", "tab\there"),
    ("control-char", "del\u{7f}"),
    ("control-char", "nel\u{85}"),
    ("control-char", "esc\u{1b}[0m"),
    // Characters Windows forbids in names.
    ("forbidden-char", "a<b"),
    ("forbidden-char", "a>b"),
    ("forbidden-char", "a\"b"),
    ("forbidden-char", "a|b"),
    ("forbidden-char", "what?"),
    ("forbidden-char", "star*"),
    // Invisible characters, including the HFS+-ignorable ones.
    ("ignorable-char", ".g\u{200c}it/config"),
    ("ignorable-char", "a\u{feff}b"),
    ("ignorable-char", "\u{202e}gpj.exe"),
    ("ignorable-char", "zero\u{200b}width"),
    // `.git` in any spelling (D5).
    ("git-dir", ".git"),
    ("git-dir", ".GIT"),
    ("git-dir", ".git/config"),
    ("git-dir", "a/.git/hooks/pre-commit"),
    ("git-dir", ".Git."),
    ("git-dir", ".git "),
    ("git-dir", "git~1"),
    ("git-dir", "GIT~2/config"),
    // Reserved device names, any case, any extension.
    ("reserved-name", "CON"),
    ("reserved-name", "con.txt"),
    ("reserved-name", "Prn"),
    ("reserved-name", "aux.md"),
    ("reserved-name", "NUL.tar.gz"),
    ("reserved-name", "com1"),
    ("reserved-name", "COM9.log"),
    ("reserved-name", "com0"),
    ("reserved-name", "lpt1"),
    ("reserved-name", "LPT9"),
    ("reserved-name", "COM\u{b9}"),
    ("reserved-name", "lpt\u{b3}.txt"),
    ("reserved-name", "dir/con"),
    ("reserved-name", "conin$"),
    ("reserved-name", "CONOUT$"),
    ("reserved-name", "con .txt"),
    // Trailing dots and spaces (Windows strips them).
    ("trailing-dot-or-space", "a."),
    ("trailing-dot-or-space", "dir./x"),
    ("trailing-dot-or-space", "a "),
    ("trailing-dot-or-space", "dir /x"),
    ("trailing-dot-or-space", "..."),
];

/// Every refused case as (class, string), including generated long ones.
pub fn refused() -> Vec<(&'static str, String)> {
    let mut cases: Vec<(&'static str, String)> = REFUSED
        .iter()
        .map(|(class, s)| (*class, (*s).to_owned()))
        .collect();
    cases.push(("too-long", "a".repeat(256)));
    cases.push(("too-long", "a/".repeat(512) + "a"));
    cases
}

/// Strings that look close to the refused ones but are valid paths.
pub const ACCEPTED: &[&str] = &[
    "workspace/_source/blog/on-margins.md",
    "modules/core.blog/1.0.0/module.toml",
    "_site/config.toml",
    ".github/workflows/ci.yml",
    "site/.well-known/security.txt",
    ".github",
    ".gitignore",
    ".gitattributes",
    "git~",
    "gitx~1",
    "console.md",
    "con-tent.md",
    "com10",
    "lpt",
    "a/b.c/d",
    "x..y",
    "...a",
    "caf\u{e9}.md",
    "\u{65e5}\u{672c}\u{8a9e}/\u{30d5}\u{30a1}\u{30a4}\u{30eb}.md",
    "Blog/README.md",
    "a b/c",
    "-dash",
    "a'b#c%d",
];
