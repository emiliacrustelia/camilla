//! Redaction for everything the spike prints or logs (04 M2, T5.1, T6.2).
//!
//! Every log line and every response body goes through `text` or `json`
//! before it reaches stdout or `out/`. A redacted token keeps no fragment of
//! its prefix pattern (`ghu_` and so on), so the acceptance grep finds nothing.

use serde_json::Value;

/// Token prefixes GitHub documents for its credential types.
const TOKEN_PREFIXES: &[(&str, &str)] = &[
    ("github_pat_", "pat"),
    ("ghu_", "ghu"),
    ("ghr_", "ghr"),
    ("ghp_", "ghp"),
    ("gho_", "gho"),
    ("ghs_", "ghs"),
];

/// JSON keys whose values are always secret, whatever they look like.
const SECRET_KEYS: &[&str] = &[
    "client_secret",
    "pem",
    "webhook_secret",
    "access_token",
    "refresh_token",
    "token",
    "code",
    "code_verifier",
    "private_key",
];

/// Profile fields: personal data, kept out of logs and reports.
const PERSONAL_KEYS: &[&str] = &[
    "name",
    "email",
    "bio",
    "company",
    "location",
    "blog",
    "twitter_username",
    "notification_email",
];

/// Hosts whose URLs may keep their query string. Any other host's query
/// (for example a signed artifact download URL) is redacted.
const QUERY_SAFE_HOSTS: &[&str] = &["github.com", "api.github.com"];

/// Query parameters redacted on every host.
const SECRET_PARAMS: &[&str] = &[
    "code",
    "client_secret",
    "code_verifier",
    "refresh_token",
    "access_token",
];

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Redacts tokens, PEM blocks, secret query parameters and foreign query strings.
pub fn text(input: &str) -> String {
    let s = pem_blocks(input);
    let s = tokens(&s);
    urls(&s)
}

fn pem_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("-----BEGIN") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        // The block ends after the "-----END ...-----" line.
        let end = after
            .find("-----END")
            .and_then(|e| after[e + 8..].find("-----").map(|t| e + 8 + t + 5));
        out.push_str("[REDACTED PEM]");
        match end {
            Some(e) => rest = &after[e..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    'outer: while i < input.len() {
        for (prefix, kind) in TOKEN_PREFIXES {
            if input[i..].starts_with(prefix) {
                let prev_ok =
                    i == 0 || !is_token_char(input[..i].chars().next_back().unwrap_or(' '));
                if prev_ok {
                    let mut j = i + prefix.len();
                    while j < input.len() && is_token_char(bytes[j] as char) {
                        j += 1;
                    }
                    out.push_str(&format!("[REDACTED {kind} token]"));
                    i = j;
                    continue 'outer;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("http") {
        out.push_str(&rest[..start]);
        let cand = &rest[start..];
        if !(cand.starts_with("https://") || cand.starts_with("http://")) {
            out.push_str("http");
            rest = &cand[4..];
            continue;
        }
        let end = cand
            .find(|c: char| {
                c.is_whitespace() || c == '"' || c == '\'' || c == '<' || c == '>' || c == ')'
            })
            .unwrap_or(cand.len());
        out.push_str(&url(&cand[..end]));
        rest = &cand[end..];
    }
    out.push_str(rest);
    out
}

/// Redacts one URL: the whole query of a foreign host, or secret parameters on GitHub hosts.
pub fn url(u: &str) -> String {
    let Some(q) = u.find('?') else {
        return u.to_string();
    };
    let (base, query) = (&u[..q], &u[q + 1..]);
    let host = base
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', ':'])
        .next()
        .unwrap_or("");
    if !QUERY_SAFE_HOSTS.contains(&host) && !host.starts_with("127.0.0.1") {
        return format!("{base}?[REDACTED query]");
    }
    let parts: Vec<String> = query
        .split('&')
        .map(|kv| {
            let k = kv.split('=').next().unwrap_or("");
            if SECRET_PARAMS.contains(&k) {
                format!("{k}=[REDACTED]")
            } else {
                kv.to_string()
            }
        })
        .collect();
    format!("{base}?{}", parts.join("&"))
}

/// Redacts a JSON value in place: secret keys by name, every string by pattern.
pub fn json(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                if SECRET_KEYS.contains(&k.as_str()) && !val.is_null() {
                    *val = Value::String("[REDACTED]".into());
                } else if PERSONAL_KEYS.contains(&k.as_str()) && val.is_string() {
                    *val = Value::String("[REDACTED personal]".into());
                } else {
                    json(val);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(json),
        Value::String(s) => *s = text(s),
        _ => {}
    }
}

/// Redacts a response body: as JSON when it parses, as text otherwise.
pub fn body(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(mut v) => {
            json(&mut v);
            serde_json::to_string_pretty(&v).unwrap_or_default()
        }
        Err(_) => text(raw),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE_GHU: &str = "ghu_TESTTESTTESTTESTTESTTESTTESTTEST";
    const FAKE_GHR: &str = "ghr_TESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTESTTEST";

    fn no_secret_left(s: &str) {
        for p in ["ghu_", "ghr_", "github_pat_", "-----BEGIN"] {
            assert!(!s.contains(p), "{p} left in {s}");
        }
    }

    #[test]
    fn m2_tokens_are_redacted_without_prefix() {
        let s = text(&format!("Authorization: Bearer {FAKE_GHU} and {FAKE_GHR}."));
        no_secret_left(&s);
        assert!(s.contains("[REDACTED ghu token]") && s.ends_with("token]."));
    }

    #[test]
    fn m2_pat_and_pem_are_redacted() {
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIE\nabc\n-----END RSA PRIVATE KEY-----\n";
        let s = text(&format!("key: {pem}pat github_pat_TEST_TEST_1234 done"));
        no_secret_left(&s);
        assert!(s.contains("[REDACTED PEM]") && s.ends_with(" done"));
    }

    #[test]
    fn m2_word_containing_prefix_is_kept() {
        assert_eq!(text("bughu_x"), "bughu_x");
    }

    #[test]
    fn m2_json_secret_keys_are_redacted() {
        let mut v = serde_json::json!({
            "client_id": "Iv23liTEST", "client_secret": "s3cr3t", "pem": "x",
            "nested": [{"refresh_token": "abc", "note": FAKE_GHU}], "code": null
        });
        json(&mut v);
        let s = v.to_string();
        no_secret_left(&s);
        assert!(!s.contains("s3cr3t") && !s.contains("abc"));
        assert!(s.contains("Iv23liTEST"));
        assert!(v["code"].is_null(), "null stays null so absence is visible");
    }

    #[test]
    fn personal_profile_fields_are_redacted() {
        let mut v = serde_json::json!({"login": "octo", "name": "Real Name", "email": "a@example.org", "id": 1});
        json(&mut v);
        let s = v.to_string();
        assert!(!s.contains("Real Name") && !s.contains("a@example.org"));
        assert!(s.contains("octo"));
    }

    #[test]
    fn m2_foreign_query_strings_are_redacted() {
        let s = text("Location: https://results.blob.core.windows.net/a/b.zip?sv=1&sig=SECRET end");
        assert_eq!(
            s,
            "Location: https://results.blob.core.windows.net/a/b.zip?[REDACTED query] end"
        );
    }

    #[test]
    fn m2_secret_params_on_github_hosts_are_redacted() {
        let s = url("http://127.0.0.1:5555/callback?code=abc123&state=xyz");
        assert_eq!(
            s,
            "http://127.0.0.1:5555/callback?code=[REDACTED]&state=xyz"
        );
        let s = url("https://github.com/login/oauth/authorize?client_id=Iv1&state=s");
        assert_eq!(
            s,
            "https://github.com/login/oauth/authorize?client_id=Iv1&state=s"
        );
    }
}
