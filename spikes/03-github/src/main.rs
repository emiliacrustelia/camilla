//! Phase 03 GitHub spike (S01, S02, S06, S07, S09, S16; DEC-2, DEC-3, D12,
//! D14, D15; 04 M2, M10, M13). Throwaway code. Secrets stay in the keychain
//! or in memory; everything printed goes through `redact` (see `log`).
//!
//! Commands (run `cargo run -q -- <command>` in spikes/03-github):
//!   register               S02: manifest flow with a loopback redirect_url
//!   convert                S02 fallback: read a pasted manifest code from stdin
//!   login                  DEC-2: OAuth web flow + PKCE S256 to loopback
//!   refresh [--probe-old-refresh]   B.4: rotate tokens, check the old ones die
//!   whoami                 GET /user and /user/installations
//!   api METHOD PATH [BODY.json]     one REST call with the user token
//!   graphql QUERY.graphql [VARS_JSON]
//!   artifact OWNER/REPO ARTIFACT_ID   S07: download via the redirect, no token on the blob host
//!   push OWNER/REPO BRANCH [--parent B] [--tree DIR] [--set PATH=TEXT]... --lease new|any|<oid> --message M
//!   forget                 delete the spike's keychain entries

mod http;
mod listener;
mod log;
mod pkce;
mod push;
mod redact;
mod store;

use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use http::{Body, Resp};
use listener::{Loopback, encode};
use store::State;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn spike_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Prints the URL for the user to open in the browser signed in as the
/// sandbox account. Opening the default browser could act as the wrong account.
fn open_browser(url: &str) {
    log::line(&format!(
        "OPEN THIS URL (sandbox account's browser): {}",
        redact::url(url)
    ));
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Takes a string field out of a JSON value as a secret, wiping the original.
fn take_secret(v: &mut Value, key: &str) -> Option<SecretString> {
    match v.get_mut(key).map(Value::take) {
        Some(Value::String(mut s)) => {
            let secret = SecretString::from(s.clone());
            s.zeroize();
            Some(secret)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- S02

fn register() -> Result<(), String> {
    log::section("S02 register: manifest flow with a loopback redirect_url");
    let lb = Loopback::bind()?;
    let state = pkce::random_b64(24)?;
    let suffix = &pkce::random_b64(6)?
        .to_ascii_lowercase()
        .replace(['-', '_'], "x")[..6];
    let template = std::fs::read_to_string(spike_dir().join("manifest.json"))
        .map_err(|e| format!("manifest.json: {e}"))?;
    let mut manifest: Value = serde_json::from_str(&template).map_err(|e| e.to_string())?;
    manifest["name"] = json!(format!("camilla-spike-{suffix}"));
    manifest["redirect_url"] = json!(format!("http://127.0.0.1:{}/manifest/callback", lb.port));
    let manifest_s = manifest.to_string();
    log::line(&format!(
        "manifest:\n```json\n{}\n```",
        serde_json::to_string_pretty(&manifest).unwrap_or_default()
    ));
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Register the spike app</title>\
         <form id=f method=post action=\"https://github.com/settings/apps/new?state={}\">\
         <input type=hidden name=manifest value=\"{}\"><button>Continue to GitHub</button></form>\
         <script>document.getElementById('f').submit()</script>",
        encode(&state),
        html_escape(&manifest_s)
    );
    let port = lb.port;
    open_browser(&format!("http://127.0.0.1:{port}/"));
    log::line("waiting up to 15 min for GitHub to redirect back…");
    let cb = lb.wait(Some(&page), "/manifest/callback", Duration::from_secs(900))?;
    log::line(&format!(
        "callback params: {:?}",
        cb.params.keys().collect::<Vec<_>>()
    ));
    log::line(&format!(
        "one-shot: port {port} closed after callback = {}",
        listener::port_is_closed(port)
    ));
    let got_state = cb.params.get("state").cloned().unwrap_or_default();
    if !pkce::same(&got_state, &state) {
        return Err("state mismatch: refusing the code (T6.2)".into());
    }
    log::line("state matches");
    let code = SecretString::from(
        cb.params
            .get("code")
            .cloned()
            .ok_or("no code in callback")?,
    );
    convert_code(&code)
}

fn convert() -> Result<(), String> {
    log::section("S02 convert: manual code paste fallback");
    eprintln!("Paste the code from the redirect URL and press Enter:");
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let code = SecretString::from(line.trim().to_string());
    line.zeroize();
    convert_code(&code)
}

fn convert_code(code: &SecretString) -> Result<(), String> {
    let url = format!(
        "{}/app-manifests/{}/conversions",
        http::API,
        code.expose_secret()
    );
    let mut r = http::call(
        "POST",
        &url,
        None,
        "application/vnd.github+json",
        Body::None,
        0,
    )?;
    http::log_resp("POST /app-manifests/[REDACTED code]/conversions", &r);
    if r.status != 201 {
        return Err(format!("conversion failed: HTTP {}", r.status));
    }
    let mut v = r.json();
    r.body.zeroize();
    // DEC-3: keep the client secret in the keychain; wipe the PEM and webhook secret.
    let secret = take_secret(&mut v, "client_secret").ok_or("no client_secret")?;
    store::put("client_secret", &secret)?;
    for k in ["pem", "webhook_secret"] {
        let had = take_secret(&mut v, k).is_some();
        log::line(&format!("{k}: received = {had}, wiped, not stored"));
    }
    let mut st = State::load();
    st.app_id = v["id"].as_u64();
    st.app_slug = v["slug"].as_str().map(String::from);
    st.client_id = v["client_id"].as_str().map(String::from);
    st.app_owner = v["owner"]["login"].as_str().map(String::from);
    st.save()?;
    log::line(&format!(
        "app registered: id {:?}, slug {:?}, owner {:?}; client secret in keychain",
        st.app_id, st.app_slug, st.app_owner
    ));
    log::line(&format!("granted permissions: {}", v["permissions"]));
    Ok(())
}

// ---------------------------------------------------------------- DEC-2

fn client_creds() -> Result<(String, SecretString), String> {
    let st = State::load();
    let id = st.client_id.ok_or("no client_id: run `register` first")?;
    Ok((id, store::get("client_secret")?))
}

fn save_tokens(v: &mut Value) -> Result<(), String> {
    let access = take_secret(v, "access_token").ok_or("no access_token in response")?;
    store::put("access_token", &access)?;
    if let Some(refresh) = take_secret(v, "refresh_token") {
        store::put("refresh_token", &refresh)?;
    }
    let mut st = State::load();
    st.access_expires_at = v["expires_in"].as_u64().map(|s| now() + s);
    st.refresh_expires_at = v["refresh_token_expires_in"].as_u64().map(|s| now() + s);
    st.save()?;
    log::line(&format!(
        "token response fields: {:?}; expires_in = {} s; refresh_token_expires_in = {} s",
        v.as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default(),
        v["expires_in"],
        v["refresh_token_expires_in"]
    ));
    Ok(())
}

fn token_endpoint(fields: Vec<(&str, &SecretString)>) -> Result<Resp, String> {
    let r = http::call(
        "POST",
        "https://github.com/login/oauth/access_token",
        None,
        "application/json",
        Body::Form(fields),
        0,
    )?;
    http::log_resp("POST https://github.com/login/oauth/access_token", &r);
    Ok(r)
}

fn login() -> Result<(), String> {
    log::section("DEC-2 login: web flow, PKCE S256, loopback redirect");
    let (client_id, secret) = client_creds()?;
    let lb = Loopback::bind()?;
    let port = lb.port;
    let state = pkce::random_b64(24)?;
    let verifier = pkce::verifier()?;
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let url = format!(
        "https://github.com/login/oauth/authorize?client_id={}&redirect_uri={}&state={}&code_challenge={}&code_challenge_method=S256",
        encode(&client_id),
        encode(&redirect),
        encode(&state),
        pkce::challenge(&verifier)
    );
    open_browser(&url);
    log::line("waiting up to 10 min for the sign-in redirect…");
    let cb = lb.wait(None, "/callback", Duration::from_secs(600))?;
    log::line(&format!(
        "callback params: {:?}",
        cb.params.keys().collect::<Vec<_>>()
    ));
    log::line(&format!(
        "one-shot: port {port} closed after callback = {}",
        listener::port_is_closed(port)
    ));
    if let Some(err) = cb.params.get("error") {
        return Err(format!(
            "authorization error: {err} {:?}",
            cb.params.get("error_description")
        ));
    }
    if !pkce::same(
        cb.params.get("state").map(String::as_str).unwrap_or(""),
        &state,
    ) {
        return Err("state mismatch: refusing the code (T6.2)".into());
    }
    log::line("state matches");
    // RFC 9207 issuer identification, when GitHub sends it (mix-up defence).
    match cb.params.get("iss").map(String::as_str) {
        Some("https://github.com/login/oauth") => {
            log::line("iss matches https://github.com/login/oauth")
        }
        Some(other) => return Err(format!("unexpected iss {other}")),
        None => log::line("no iss parameter"),
    }
    let code = SecretString::from(cb.params.get("code").cloned().ok_or("no code")?);
    let cid = SecretString::from(client_id);
    let red = SecretString::from(redirect);
    let r = token_endpoint(vec![
        ("client_id", &cid),
        ("client_secret", &secret),
        ("code", &code),
        ("redirect_uri", &red),
        ("code_verifier", &verifier),
    ])?;
    let mut v = r.json();
    if v.get("error").is_some() {
        return Err(format!("token exchange refused: {}", v["error"]));
    }
    save_tokens(&mut v)?;
    whoami_save()
}

fn whoami_save() -> Result<(), String> {
    let t = store::get("access_token")?;
    let r = http::api("GET", "/user", &t, None)?;
    let v = r.json();
    let mut st = State::load();
    st.user_login = v["login"].as_str().map(String::from);
    st.user_id = v["id"].as_u64();
    st.save()?;
    log::line(&format!(
        "signed in as {:?} (id {:?})",
        st.user_login, st.user_id
    ));
    Ok(())
}

fn refresh(probe_old_refresh: bool) -> Result<(), String> {
    log::section("B.4 refresh: rotation");
    let (client_id, secret) = client_creds()?;
    let old_access = store::get("access_token")?;
    let old_refresh = store::get("refresh_token")?;
    let cid = SecretString::from(client_id);
    let grant = SecretString::from("refresh_token".to_string());
    let r = token_endpoint(vec![
        ("client_id", &cid),
        ("client_secret", &secret),
        ("grant_type", &grant),
        ("refresh_token", &old_refresh),
    ])?;
    let mut v = r.json();
    if v.get("error").is_some() {
        return Err(format!("refresh refused: {}", v["error"]));
    }
    save_tokens(&mut v)?;
    log::line("old access token after refresh:");
    let _ = http::api("GET", "/user", &old_access, None)?;
    if probe_old_refresh {
        log::line("old refresh token after refresh:");
        let r = token_endpoint(vec![
            ("client_id", &cid),
            ("client_secret", &secret),
            ("grant_type", &grant),
            ("refresh_token", &old_refresh),
        ])?;
        let mut v = r.json();
        if v.get("access_token").is_some() {
            log::line("old refresh token still worked (unexpected); storing the result");
            save_tokens(&mut v)?;
        }
        log::line("new access token still valid?");
        let _ = http::api("GET", "/user", &store::get("access_token")?, None)?;
    }
    Ok(())
}

/// The current user token, refreshed when it is about to expire.
fn token() -> Result<SecretString, String> {
    let st = State::load();
    if st.access_expires_at.is_some_and(|t| t < now() + 120) {
        refresh(false)?;
    }
    store::get("access_token")
}

// ---------------------------------------------------------------- generic calls

fn read_json(path: &str) -> Result<Value, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&s).map_err(|e| format!("{path}: {e}"))
}

fn api_cmd(args: &[String]) -> Result<(), String> {
    let (method, path) = (args.first().ok_or("METHOD")?, args.get(1).ok_or("PATH")?);
    let body = args.get(2).map(|p| read_json(p)).transpose()?;
    log::section(&format!("api {method} {path}"));
    http::api(method, path, &token()?, body.as_ref())?;
    Ok(())
}

fn graphql_cmd(args: &[String]) -> Result<(), String> {
    let query =
        std::fs::read_to_string(args.first().ok_or("QUERY file")?).map_err(|e| e.to_string())?;
    let vars: Value = match args.get(1) {
        Some(s) => serde_json::from_str(s).map_err(|e| format!("vars: {e}"))?,
        None => json!({}),
    };
    log::section(&format!("graphql {} {vars}", args[0]));
    http::api(
        "POST",
        "/graphql",
        &token()?,
        Some(&json!({ "query": query, "variables": vars })),
    )?;
    Ok(())
}

fn artifact_cmd(args: &[String]) -> Result<(), String> {
    let (repo, id) = (
        args.first().ok_or("OWNER/REPO")?,
        args.get(1).ok_or("ARTIFACT_ID")?,
    );
    log::section(&format!("S07 artifact download {repo} {id}"));
    let r = http::api(
        "GET",
        &format!("/repos/{repo}/actions/artifacts/{id}/zip"),
        &token()?,
        None,
    )?;
    let loc = r
        .header("location")
        .ok_or(format!("no redirect (HTTP {})", r.status))?
        .to_string();
    let host = loc
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("");
    log::line(&format!(
        "redirect host: {host} (fetched without the token)"
    ));
    let (status, bytes) = http::download(&loc)?;
    let path = log::out_dir().join(format!("artifact-{id}.zip"));
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    log::line(&format!(
        "download -> HTTP {status}, {} bytes, zip magic = {}, sha256 {}, saved to out/artifact-{id}.zip",
        bytes.len(),
        bytes.starts_with(b"PK\x03\x04"),
        Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    Ok(())
}

fn push_cmd(args: &[String]) -> Result<(), String> {
    let (repo, branch) = (
        args.first().ok_or("OWNER/REPO")?,
        args.get(1).ok_or("BRANCH")?,
    );
    let (mut parent, mut tree, mut lease, mut message, mut set) =
        (None, None, None, None, Vec::new());
    let mut it = args[2..].iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--parent" => parent = Some(val()?),
            "--tree" => tree = Some(PathBuf::from(val()?)),
            "--lease" => lease = Some(val()?),
            "--message" => message = Some(val()?),
            "--set" => {
                let v = val()?;
                let (p, t) = v.split_once('=').ok_or("--set PATH=TEXT")?;
                set.push((p.to_string(), t.to_string()));
            }
            x => return Err(format!("unknown flag {x}")),
        }
    }
    let lease = match lease.as_deref().ok_or("--lease is required")? {
        "new" => push::Lease::New,
        "any" => push::Lease::Any,
        oid => push::Lease::At(git2::Oid::from_str(oid).map_err(|e| e.to_string())?),
    };
    let st = State::load();
    let login = st.user_login.clone().ok_or("no user: run `login` first")?;
    let email = format!(
        "{}+{}@users.noreply.github.com",
        st.user_id.unwrap_or(0),
        login
    );
    log::section(&format!("push {repo} {branch}"));
    let spec = push::Spec {
        repo,
        branch,
        parent: parent.as_deref(),
        tree_dir: tree.as_deref(),
        set: &set,
        message: message.as_deref().unwrap_or("spike commit"),
        author_name: &login,
        author_email: &email,
        lease,
    };
    let oid = push::compose_and_push(&spec, &token()?)?;
    log::line(&format!("pushed {oid}"));
    Ok(())
}

fn whoami() -> Result<(), String> {
    log::section("whoami");
    let t = token()?;
    http::api("GET", "/user", &t, None)?;
    http::api("GET", "/user/installations", &t, None)?;
    Ok(())
}

fn forget() {
    for k in ["client_secret", "access_token", "refresh_token"] {
        store::delete(k);
    }
    log::line("keychain entries deleted");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    let res = match args.first().map(String::as_str) {
        Some("register") => register(),
        Some("convert") => convert(),
        Some("login") => login(),
        Some("refresh") => refresh(rest.iter().any(|a| a == "--probe-old-refresh")),
        Some("whoami") => whoami(),
        Some("api") => api_cmd(&rest),
        Some("graphql") => graphql_cmd(&rest),
        Some("artifact") => artifact_cmd(&rest),
        Some("push") => push_cmd(&rest),
        Some("forget") => {
            forget();
            Ok(())
        }
        _ => Err("usage: see the comment at the top of src/main.rs".into()),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::line(&format!("ERROR: {e}"));
            ExitCode::FAILURE
        }
    }
}
