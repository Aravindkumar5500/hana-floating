use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use keyring::Entry;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const KEYRING_SERVICE: &str = "dev.hana.terminalbuddy.google";
const KEYRING_USER: &str = "oauth-readonly-token";
const SCOPES: &str =
    "https://www.googleapis.com/auth/gmail.readonly https://www.googleapis.com/auth/calendar.readonly";

#[derive(Serialize, Deserialize, Clone)]
struct StoredToken {
    client_id: String,
    client_secret: Option<String>,
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleStatus {
    pub connected: bool,
    pub client_id: Option<String>,
    pub message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleEmailSummary {
    pub id: String,
    pub from: String,
    pub subject: String,
    pub date: String,
    pub snippet: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCalendarEvent {
    pub id: String,
    pub title: String,
    pub time_hhmm: String,
    pub date_iso: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleSyncResult {
    pub emails: Vec<GoogleEmailSummary>,
    pub events: Vec<GoogleCalendarEvent>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn keyring_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| format!("Credential Manager error: {e}"))
}

fn load_token() -> Result<Option<StoredToken>, String> {
    let entry = keyring_entry()?;
    match entry.get_password() {
        Ok(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| format!("Corrupt stored token: {e}")),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Could not read Windows Credential Manager: {e}")),
    }
}

fn save_token(token: &StoredToken) -> Result<(), String> {
    let entry = keyring_entry()?;
    let json = serde_json::to_string(token).map_err(|e| e.to_string())?;
    entry
        .set_password(&json)
        .map_err(|e| format!("Could not save token to Windows Credential Manager: {e}"))
}

fn delete_token() -> Result<(), String> {
    let entry = keyring_entry()?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Could not clear token: {e}")),
    }
}

fn random_urlsafe(bytes_len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes_len];
    getrandom::getrandom(&mut buf).map_err(|e| format!("RNG error: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(&buf))
}

fn pkce_challenge(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

fn open_system_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?") {
        return Err("Blocked non-Google OAuth redirect URL.".into());
    }
    #[cfg(windows)]
    {
        let escaped = url.replace('\'', "''");
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &format!("Start-Process '{escaped}'")])
            .spawn()
            .map_err(|e| format!("Could not open browser: {e}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err("Browser OAuth launch is currently implemented for Windows.".into())
    }
}

fn wait_for_oauth_callback(listener: TcpListener, expected_state: &str) -> Result<String, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Socket error: {e}"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err("Google sign-in timed out after 3 minutes. Please try again.".into());
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(format!("OAuth callback failed: {e}")),
        }
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));

    let mut buffer = [0u8; 4096];
    let n = stream
        .read(&mut buffer)
        .map_err(|e| format!("Could not read OAuth redirect: {e}"))?;
    let request = String::from_utf8_lossy(&buffer[..n]);
    let first_line = request.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
    let parsed = Url::parse(&format!("http://127.0.0.1{path}"))
        .map_err(|_| "Invalid OAuth redirect URL".to_string())?;

    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "error" => error = Some(v.into_owned()),
            _ => {}
        }
    }

    let ok = error.is_none() && state.as_deref() == Some(expected_state) && code.is_some();
    let html = if ok {
        "<html><body style='font-family:Segoe UI;background:#0d1721;color:#eef5fa;padding:40px'><h2>Terminal Buddy Connected</h2><p>Read-only Gmail &amp; Calendar access is enabled. You can close this tab.</p></body></html>"
    } else {
        "<html><body style='font-family:Segoe UI;background:#0d1721;color:#ffb4a9;padding:40px'><h2>Authorization Cancelled</h2><p>You can close this tab and try again in Terminal Buddy.</p></body></html>"
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();

    if let Some(err) = error {
        return Err(format!("Google denied authorization: {err}"));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("OAuth state mismatch (possible CSRF). Please try again.".into());
    }
    code.ok_or_else(|| "Google did not return an authorization code.".into())
}

async fn ensure_fresh_access_token(client: &reqwest::Client) -> Result<String, String> {
    let mut token = load_token()?.ok_or_else(|| "Google is not connected yet.".to_string())?;
    if token.expires_at > now_secs() + 60 {
        return Ok(token.access_token);
    }

    let mut form = vec![
        ("client_id", token.client_id.clone()),
        ("refresh_token", token.refresh_token.clone()),
        ("grant_type", "refresh_token".to_string()),
    ];
    if let Some(secret) = token.client_secret.clone().filter(|s| !s.trim().is_empty()) {
        form.push(("client_secret", secret));
    }

    let resp = client
        .post("https://oauth2.googleapis.com/token")
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("Token refresh failed: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        return Err(format!("Google token refresh failed (HTTP {status}). Reconnect in AI & Cost."));
    }
    let data: Value = resp.json().await.map_err(|e| format!("Invalid token JSON: {e}"))?;
    let new_access = data
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing access_token in refresh response.".to_string())?;
    let expires_in = data.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);
    token.access_token = new_access.to_string();
    token.expires_at = now_secs() + expires_in;
    save_token(&token)?;
    Ok(token.access_token)
}

#[tauri::command]
pub fn google_status() -> GoogleStatus {
    match load_token() {
        Ok(Some(t)) => GoogleStatus {
            connected: true,
            client_id: Some(t.client_id),
            message: Some("Connected (Read-Only: Gmail & Calendar)".into()),
        },
        Ok(None) => GoogleStatus {
            connected: false,
            client_id: None,
            message: Some("Not connected".into()),
        },
        Err(err) => GoogleStatus {
            connected: false,
            client_id: None,
            message: Some(err),
        },
    }
}

pub async fn google_disconnect_inner() -> Result<(), String> {
    if let Ok(Some(token)) = load_token() {
        let revoke_target = if !token.refresh_token.trim().is_empty() {
            token.refresh_token.clone()
        } else {
            token.access_token.clone()
        };
        if !revoke_target.trim().is_empty() {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
            {
                let _ = client
                    .post("https://oauth2.googleapis.com/revoke")
                    .form(&[("token", revoke_target.as_str())])
                    .send()
                    .await;
            }
        }
    }
    delete_token()
}

#[tauri::command]
pub async fn google_disconnect(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "assistant" {
        return Err("Google disconnect is only permitted from the Assistant Workspace window.".into());
    }
    google_disconnect_inner().await
}

#[tauri::command]
pub async fn google_connect(
    window: tauri::WebviewWindow,
    client_id: String,
    client_secret: Option<String>,
) -> Result<GoogleStatus, String> {
    if window.label() != "assistant" {
        return Err("Google connect is only permitted from the Assistant Workspace window.".into());
    }
    let cid = client_id.trim().to_string();
    if cid.is_empty() {
        return Err("Paste your free Google Cloud Desktop OAuth Client ID first.".into());
    }
    let csecret = client_secret
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not start local OAuth listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not read local listener port: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let verifier = random_urlsafe(32)?;
    let challenge = pkce_challenge(&verifier);
    let state = random_urlsafe(16)?;

    let mut auth_url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .map_err(|e| e.to_string())?;
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", &cid)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");

    let final_url = auth_url.as_str().replace('+', "%20");
    open_system_browser(&final_url)?;

    let expected_state = state.clone();
    let code = tauri::async_runtime::spawn_blocking(move || {
        wait_for_oauth_callback(listener, &expected_state)
    })
    .await
    .map_err(|e| e.to_string())??;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut form = vec![
        ("client_id", cid.clone()),
        ("code", code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect_uri),
        ("grant_type", "authorization_code".to_string()),
    ];
    if let Some(secret) = csecret.clone() {
        form.push(("client_secret", secret));
    }

    let resp = client
        .post("https://oauth2.googleapis.com/token")
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("Token exchange failed: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let mut safe: String = text.chars().take(180).collect();
        if let Some(secret) = csecret.as_deref() {
            safe = redact_google_secret(&safe, secret);
        }
        return Err(format!("Google token exchange returned {status}: {safe}"));
    }
    let data: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Google token response: {e}"))?;
    let access_token = data
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Google response missing access_token.".to_string())?;
    let refresh_token = data
        .get("refresh_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Google response missing refresh_token. Try disconnecting & re-approving.".to_string())?;
    let expires_in = data.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);

    save_token(&StoredToken {
        client_id: cid.clone(),
        client_secret: csecret,
        access_token: access_token.to_string(),
        refresh_token: refresh_token.to_string(),
        expires_at: now_secs() + expires_in,
    })?;

    Ok(GoogleStatus {
        connected: true,
        client_id: Some(cid),
        message: Some("Connected (Read-Only: Gmail & Calendar)".into()),
    })
}

fn header_value(payload: &Value, name: &str) -> String {
    payload
        .pointer("/payload/headers")
        .and_then(Value::as_array)
        .and_then(|headers| {
            headers.iter().find(|h| {
                h.get("name")
                    .and_then(Value::as_str)
                    .map(|n| n.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
        })
        .and_then(|h| h.get("value").and_then(Value::as_str))
        .unwrap_or("")
        .to_string()
}

fn redact_google_secret(text: &str, secret: &str) -> String {
    if secret.trim().is_empty() {
        return text.to_string();
    }
    text.replace(secret, "[REDACTED]")
}

fn parse_event_datetime(raw: &str) -> Option<(String, String)> {
    // Handles RFC3339 timestamps like "2026-12-19T14:30:00+05:30" or all-day "2026-12-19".
    if !raw.is_ascii() {
        return None;
    }
    if raw.len() >= 16 && raw.as_bytes().get(10) == Some(&b'T') {
        let date_iso = raw.get(..10)?.to_string();
        let time_hhmm = raw.get(11..16)?.to_string();
        return Some((date_iso, time_hhmm));
    }
    if raw.len() == 10 {
        return raw.get(..10).map(|d| (d.to_string(), "09:00".to_string()));
    }
    None
}

#[tauri::command]
pub async fn google_sync_readonly() -> Result<GoogleSyncResult, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let access_token = ensure_fresh_access_token(&client).await?;

    // 1. Read-only Gmail unread messages (metadata + snippet only, max 5)
    let mut emails = Vec::new();
    let list_resp = client
        .get("https://gmail.googleapis.com/gmail/v1/users/me/messages")
        .query(&[("q", "is:unread"), ("maxResults", "5")])
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Gmail list failed: {e}"))?;

    if !list_resp.status().is_success() {
        return Err(format!(
            "Gmail sync failed (HTTP {}). Reconnect Google in AI & Cost if needed.",
            list_resp.status()
        ));
    }
    let body: Value = list_resp.json().await.unwrap_or(Value::Null);
    if let Some(items) = body.get("messages").and_then(Value::as_array) {
        for item in items.iter().take(5) {
            let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
            let msg_resp = client
                .get(format!(
                    "https://gmail.googleapis.com/gmail/v1/users/me/messages/{id}"
                ))
                .query(&[
                    ("format", "metadata"),
                    ("metadataHeaders", "From"),
                    ("metadataHeaders", "Subject"),
                    ("metadataHeaders", "Date"),
                ])
                .bearer_auth(&access_token)
                .send()
                .await;
            if let Ok(resp) = msg_resp {
                if resp.status().is_success() {
                    if let Ok(data) = resp.json::<Value>().await {
                        emails.push(GoogleEmailSummary {
                            id: id.to_string(),
                            from: header_value(&data, "From"),
                            subject: header_value(&data, "Subject"),
                            date: header_value(&data, "Date"),
                            snippet: data
                                .get("snippet")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        });
                    }
                }
            }
        }
    }

    // 2. Read-only Google Calendar upcoming events (next 24h window)
    let mut events = Vec::new();
    let start = now_secs();
    let end = start + 86_400;
    let time_min = format_unix_rfc3339(start);
    let time_max = format_unix_rfc3339(end);

    let cal_resp = client
        .get("https://www.googleapis.com/calendar/v3/calendars/primary/events")
        .query(&[
            ("timeMin", time_min.as_str()),
            ("timeMax", time_max.as_str()),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "10"),
        ])
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Calendar list failed: {e}"))?;

    if !cal_resp.status().is_success() {
        return Err(format!(
            "Calendar sync failed (HTTP {}). Reconnect Google in AI & Cost if needed.",
            cal_resp.status()
        ));
    }
    let body: Value = cal_resp.json().await.unwrap_or(Value::Null);
    if let Some(items) = body.get("items").and_then(Value::as_array) {
        for item in items {
            let id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let title = item
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("Calendar Event")
                .to_string();
            let raw_start = item
                .pointer("/start/dateTime")
                .or_else(|| item.pointer("/start/date"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Some((date_iso, time_hhmm)) = parse_event_datetime(raw_start) {
                events.push(GoogleCalendarEvent {
                    id,
                    title,
                    time_hhmm,
                    date_iso,
                });
            }
        }
    }

    Ok(GoogleSyncResult { emails, events })
}

fn format_unix_rfc3339(secs: u64) -> String {
    // Civil date conversion from Unix epoch seconds (Howard Hinnant algorithm).
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_s256_pkce_challenge() {
        let challenge = pkce_challenge("test-verifier");
        assert!(!challenge.is_empty());
        assert!(!challenge.contains('='));
        assert!(!challenge.contains('+'));
        assert!(!challenge.contains('/'));
    }

    #[test]
    fn parses_rfc3339_and_all_day_dates() {
        assert_eq!(
            parse_event_datetime("2026-12-19T14:30:00+05:30"),
            Some(("2026-12-19".into(), "14:30".into()))
        );
        assert_eq!(
            parse_event_datetime("2026-12-19"),
            Some(("2026-12-19".into(), "09:00".into()))
        );
    }

    #[test]
    fn formats_unix_epoch_to_rfc3339() {
        assert_eq!(format_unix_rfc3339(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn parse_event_datetime_handles_invalid_and_utf8_safely() {
        assert_eq!(parse_event_datetime(""), None);
        assert_eq!(parse_event_datetime("2026-12"), None);
        assert_eq!(parse_event_datetime("日本語T12:00:00Z"), None);
    }

    #[test]
    fn redacts_google_secret_from_errors() {
        assert_eq!(
            redact_google_secret("bad secret=my-client-secret", "my-client-secret"),
            "bad secret=[REDACTED]"
        );
    }
}
