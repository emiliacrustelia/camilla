//! GitHub HTTP calls. Tokens go only into the `Authorization` header or a
//! form body, never into a URL, argv or a log line (04 M2). Every response
//! is logged through `redact`.

use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use ureq::Agent;
use ureq::config::RedirectAuthHeaders;

use crate::{log, redact};

pub const API: &str = "https://api.github.com";
const API_VERSION: &str = "2022-11-28";

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Resp {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Headers worth keeping in the log.
const LOGGED_HEADERS: &[&str] = &[
    "x-github-request-id",
    "x-accepted-github-permissions",
    "x-oauth-scopes",
    "x-ratelimit-remaining",
    "location",
    "content-type",
    "github-authentication-token-expiration",
];

fn agent(max_redirects: u32) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(max_redirects)
        .max_redirects_will_error(false)
        .redirect_auth_headers(RedirectAuthHeaders::Never)
        .user_agent("camilla-gh-spike")
        .build()
        .into()
}

pub enum Body<'a> {
    None,
    Json(&'a Value),
    /// Form fields; values may be secrets and are exposed only here.
    Form(Vec<(&'a str, &'a SecretString)>),
}

/// One request. `max_redirects` is 0 for artifact downloads, so the signed
/// location is logged (redacted) and fetched without the token.
pub fn call(
    method: &str,
    url: &str,
    token: Option<&SecretString>,
    accept: &str,
    body: Body,
    max_redirects: u32,
) -> Result<Resp, String> {
    let a = agent(max_redirects);
    let auth = token.map(|t| format!("Bearer {}", t.expose_secret()));
    macro_rules! hdrs {
        ($rb:expr) => {{
            let mut rb = $rb
                .header("Accept", accept)
                .header("X-GitHub-Api-Version", API_VERSION);
            if let Some(a) = &auth {
                rb = rb.header("Authorization", a.as_str());
            }
            rb
        }};
    }
    let res = match method {
        "GET" => hdrs!(a.get(url)).call(),
        "DELETE" => hdrs!(a.delete(url)).call(),
        "POST" | "PUT" | "PATCH" => {
            let rb = match method {
                "POST" => hdrs!(a.post(url)),
                "PUT" => hdrs!(a.put(url)),
                _ => hdrs!(a.patch(url)),
            };
            match body {
                Body::None => rb.send_empty(),
                Body::Json(v) => rb.send_json(v),
                Body::Form(fields) => {
                    rb.send_form(fields.iter().map(|(k, v)| (*k, v.expose_secret())))
                }
            }
        }
        m => return Err(format!("unsupported method {m}")),
    };
    let mut resp = res.map_err(|e| redact::text(&format!("{method} {url}: {e}")))?;
    let status = resp.status().as_u16();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = resp
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()
        .map(|b| {
            String::from_utf8(b.clone())
                .unwrap_or_else(|_| format!("<{} bytes of binary>", b.len()))
        })
        .map_err(|e| e.to_string())?;
    Ok(Resp {
        status,
        headers,
        body,
    })
}

/// Same as `call`, but returns raw bytes (artifact zips).
pub fn download(url: &str) -> Result<(u16, Vec<u8>), String> {
    let a = agent(0);
    let mut resp = a
        .get(url)
        .call()
        .map_err(|e| redact::text(&e.to_string()))?;
    let status = resp.status().as_u16();
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(500 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    Ok((status, bytes))
}

/// Logs a response: status, the useful headers and the redacted body.
pub fn log_resp(label: &str, r: &Resp) {
    log::line(&format!("{label} -> HTTP {}", r.status));
    for (k, v) in &r.headers {
        if LOGGED_HEADERS.contains(&k.to_ascii_lowercase().as_str()) {
            log::line(&format!("  {k}: {v}"));
        }
    }
    let mut b = redact::body(&r.body);
    if b.len() > 8000 && std::env::var_os("SPIKE_FULL").is_none() {
        let mut cut = 8000;
        while !b.is_char_boundary(cut) {
            cut -= 1;
        }
        b.truncate(cut);
        b.push_str("\n…(truncated)");
    }
    if !b.is_empty() {
        log::line(&format!("```json\n{b}\n```"));
    }
}

/// REST call against api.github.com with the user token, logged.
pub fn api(
    method: &str,
    path: &str,
    token: &SecretString,
    body: Option<&Value>,
) -> Result<Resp, String> {
    let url = if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{API}{path}")
    };
    let r = call(
        method,
        &url,
        Some(token),
        "application/vnd.github+json",
        body.map(Body::Json).unwrap_or(Body::None),
        0,
    )?;
    log_resp(&format!("{method} {path}"), &r);
    Ok(r)
}
