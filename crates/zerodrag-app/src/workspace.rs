use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use zerodrag_win::vault;

const GOOGLE_VAULT_PROVIDER: &str = "google_workspace";
const GOOGLE_VAULT_PROFILE: &str = "oauth_access_token";
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CSV_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CSV_ROWS: usize = 200;
const MAX_ERROR_BODY_LEN: usize = 500;

/// Reads the Google Workspace OAuth2 access token from Windows Credential Manager (DPAPI).
pub fn read_google_oauth_token() -> Result<String, String> {
    let target = vault::target_name(GOOGLE_VAULT_PROVIDER, GOOGLE_VAULT_PROFILE);
    #[cfg(target_os = "linux")]
    {
        let token =
            vault::read_secret(GOOGLE_VAULT_PROVIDER, GOOGLE_VAULT_PROFILE).map_err(|err| {
                format!("Google Workspace token unavailable in Secret Service ({target}): {err}")
            })?;
        if token.trim().is_empty() {
            return Err(format!(
                "Empty Google Workspace token in Secret Service ({target})"
            ));
        }
        Ok(token.trim().to_string())
    }
    #[cfg(not(target_os = "linux"))]
    match vault::read_secret(GOOGLE_VAULT_PROVIDER, GOOGLE_VAULT_PROFILE) {
        Ok(token) if token.trim().is_empty() => Err(format!(
            "Google Workspace OAuth2 access token is empty in Windows Credential Manager (target: {target}). Store a valid access token before calling Google Workspace tools."
        )),
        Ok(token) => Ok(token.trim().to_string()),
        Err(vault::VaultError::NotFound(_)) => Err(format!(
            "Google Workspace OAuth2 access token not found in Windows Credential Manager (target: {target}). Store a valid OAuth2 access token under provider '{GOOGLE_VAULT_PROVIDER}' and profile '{GOOGLE_VAULT_PROFILE}'."
        )),
        Err(err) => Err(format!(
            "Failed to read Google Workspace OAuth2 access token from Windows Credential Manager: {err}"
        )),
    }
}

fn http_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let built = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|err| format!("Failed to initialize HTTP client: {err}"))?;
    Ok(CLIENT.get_or_init(|| built))
}

fn percent_encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

fn sanitize_header(value: &str) -> String {
    value.replace(['\r', '\n'], " ").trim().to_string()
}

/// Builds an RFC-2822 plain-text message and encodes it with base64url (no padding)
/// for the Gmail `users.drafts.create` endpoint.
pub fn build_gmail_draft_raw(to: &str, subject: &str, body: &str) -> String {
    let to_clean = sanitize_header(to);
    let subject_clean = sanitize_header(subject);
    let subject_header = if subject_clean.is_ascii() {
        subject_clean
    } else {
        format!("=?UTF-8?B?{}?=", STANDARD.encode(subject_clean.as_bytes()))
    };
    let mime = format!(
        "To: {to_clean}\r\nSubject: {subject_header}\r\nContent-Type: text/plain; charset=utf-8\r\nMIME-Version: 1.0\r\n\r\n{body}"
    );
    URL_SAFE_NO_PAD.encode(mime.as_bytes())
}

fn parse_csv_records(input: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && current.is_empty() {
            in_quotes = true;
        } else if ch == ',' {
            fields.push(std::mem::take(&mut current));
        } else if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if !fields.is_empty() || !current.trim().is_empty() {
                fields.push(std::mem::take(&mut current));
                records.push(std::mem::take(&mut fields));
            } else {
                current.clear();
            }
        } else {
            current.push(ch);
        }
    }

    if !fields.is_empty() || !current.trim().is_empty() {
        fields.push(current);
        records.push(fields);
    }

    records
}

/// Safe local headless CSV reader returning `{ headers, rows, truncated }`.
/// `max_rows` is clamped to at most 200 data rows.
pub fn office_read_csv(path: &str, max_rows: usize) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    let home = std::env::home_dir().ok_or("Missing home directory")?;
    #[cfg(not(target_os = "linux"))]
    let home = std::env::var_os("USERPROFILE")
        .map(std::path::PathBuf::from)
        .ok_or("Missing user profile")?;
    let roots = ["Documents", "Downloads", "Desktop"].map(|dir| home.join(dir));
    read_csv_under(path, max_rows, &roots)
}

fn read_csv_under(
    path: &str,
    max_rows: usize,
    roots: &[std::path::PathBuf],
) -> Result<Value, String> {
    let trimmed = path.trim();
    #[cfg(windows)]
    let invalid_local_path = trimmed.starts_with(['\\', '/'])
        || trimmed.chars().skip(2).any(|c| c == ':')
        || !Path::new(trimmed).is_absolute();
    #[cfg(not(windows))]
    let invalid_local_path = !Path::new(trimmed).is_absolute();
    if invalid_local_path {
        return Err("CSV requires a local absolute path".into());
    }
    if trimmed.is_empty() {
        return Err("CSV path must not be empty.".into());
    }
    let file_path = Path::new(trimmed);
    let is_csv = file_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"));
    if !is_csv {
        return Err(format!("Only .csv files are supported (got '{trimmed}')."));
    }
    let canonical = file_path
        .canonicalize()
        .map_err(|err| format!("Failed to read CSV file: {err}"))?;
    if !roots.iter().any(|root| {
        root.canonicalize()
            .is_ok_and(|dir| canonical.starts_with(dir))
    }) || !canonical
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        || !canonical.is_file()
    {
        return Err("CSV must be in Documents, Downloads or Desktop".into());
    }
    let file_path = &canonical;
    let meta = std::fs::metadata(file_path)
        .map_err(|err| format!("Failed to read CSV file '{trimmed}': {err}"))?;
    if meta.len() > MAX_CSV_BYTES {
        return Err(format!(
            "CSV file '{trimmed}' exceeds maximum size of {MAX_CSV_BYTES} bytes ({} bytes).",
            meta.len()
        ));
    }
    let content = std::fs::read_to_string(file_path)
        .map_err(|err| format!("Failed to read CSV file '{trimmed}': {err}"))?;

    let limit = max_rows.min(MAX_CSV_ROWS);
    let stripped = content.strip_prefix('\u{FEFF}').unwrap_or(&content);
    let mut records = parse_csv_records(stripped).into_iter();
    let Some(headers) = records.next() else {
        return Ok(json!({
            "headers": [],
            "rows": [],
            "truncated": false,
        }));
    };

    let mut rows = Vec::new();
    let mut truncated = false;

    for record in records {
        if rows.len() >= limit {
            truncated = true;
            break;
        }
        rows.push(record);
    }

    Ok(json!({
        "headers": headers,
        "rows": rows,
        "truncated": truncated,
    }))
}

async fn send_json_request(req: reqwest::RequestBuilder, label: &str) -> Result<Value, String> {
    let resp = req
        .send()
        .await
        .map_err(|err| format!("{label} request failed: {err}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|err| format!("{label} failed to read response body: {err}"))?;

    if !status.is_success() {
        let snippet: String = body.chars().take(MAX_ERROR_BODY_LEN).collect();
        return Err(format!("{label} returned HTTP {status}: {snippet}"));
    }

    serde_json::from_str(&body).map_err(|err| format!("{label} returned invalid JSON: {err}"))
}

/// Lists Gmail threads for the authenticated user (read-only).
pub async fn gmail_list_threads(max_results: u32) -> Result<Value, String> {
    let token = read_google_oauth_token()?;
    let client = http_client()?;
    let capped = max_results.clamp(1, 100);
    let url = format!("https://gmail.googleapis.com/gmail/v1/users/me/threads?maxResults={capped}");
    send_json_request(client.get(url).bearer_auth(token), "gmail_list_threads").await
}

/// Fetches Gmail message metadata by message ID (read-only).
pub async fn gmail_get_message(message_id: &str) -> Result<Value, String> {
    let id = message_id.trim();
    if id.is_empty() {
        return Err("message_id must not be empty.".into());
    }
    let token = read_google_oauth_token()?;
    let client = http_client()?;
    let encoded_id = percent_encode_path_segment(id);
    let url = format!(
        "https://gmail.googleapis.com/gmail/v1/users/me/messages/{encoded_id}?format=metadata"
    );
    send_json_request(client.get(url).bearer_auth(token), "gmail_get_message").await
}

/// Creates a Gmail draft (strictly draft-only; never auto-sends).
pub async fn gmail_create_draft(to: &str, subject: &str, body: &str) -> Result<Value, String> {
    if to.trim().is_empty() {
        return Err("Recipient 'to' must not be empty.".into());
    }
    let token = read_google_oauth_token()?;
    let client = http_client()?;
    let raw = build_gmail_draft_raw(to, subject, body);
    let payload = json!({
        "message": {
            "raw": raw,
        }
    });
    send_json_request(
        client
            .post("https://gmail.googleapis.com/gmail/v1/users/me/drafts")
            .bearer_auth(token)
            .json(&payload),
        "gmail_create_draft",
    )
    .await
}

/// Reads values from a Google Sheets A1 range.
pub async fn sheets_read_range(spreadsheet_id: &str, range: &str) -> Result<Value, String> {
    let id = spreadsheet_id.trim();
    let rng = range.trim();
    if id.is_empty() || rng.is_empty() {
        return Err("spreadsheet_id and range must not be empty.".into());
    }
    let token = read_google_oauth_token()?;
    let client = http_client()?;
    let encoded_id = percent_encode_path_segment(id);
    let encoded_range = percent_encode_path_segment(rng);
    let url = format!(
        "https://sheets.googleapis.com/v4/spreadsheets/{encoded_id}/values/{encoded_range}"
    );
    send_json_request(client.get(url).bearer_auth(token), "sheets_read_range").await
}

/// Updates values in a Google Sheets A1 range with `valueInputOption=RAW`.
pub async fn sheets_update_range(
    spreadsheet_id: &str,
    range: &str,
    values: Vec<Vec<Value>>,
) -> Result<Value, String> {
    let id = spreadsheet_id.trim();
    let rng = range.trim();
    if id.is_empty() || rng.is_empty() {
        return Err("spreadsheet_id and range must not be empty.".into());
    }
    let token = read_google_oauth_token()?;
    let client = http_client()?;
    let encoded_id = percent_encode_path_segment(id);
    let encoded_range = percent_encode_path_segment(rng);
    let url = format!(
        "https://sheets.googleapis.com/v4/spreadsheets/{encoded_id}/values/{encoded_range}?valueInputOption=RAW"
    );
    let payload = json!({ "values": values });
    send_json_request(
        client.put(url).bearer_auth(token).json(&payload),
        "sheets_update_range",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_gmail_draft_raw_encodes_rfc2822_base64url_no_pad() {
        let raw = build_gmail_draft_raw("alice@example.com", "Hello\r\nInjected", "Body text");
        assert!(!raw.contains('='));
        assert!(!raw.contains('+'));
        assert!(!raw.contains('/'));

        let decoded = URL_SAFE_NO_PAD
            .decode(raw.as_bytes())
            .expect("valid base64url no-pad");
        let text = String::from_utf8(decoded).expect("valid utf-8");
        assert!(text.contains("To: alice@example.com\r\n"));
        assert!(text.contains("Subject: Hello  Injected\r\n"));
        assert!(text.contains("Content-Type: text/plain; charset=utf-8\r\n"));
        assert!(text.ends_with("\r\n\r\nBody text"));
    }

    #[test]
    fn office_read_csv_parses_quotes_and_clamps_max_rows() {
        let path = std::env::temp_dir().join(format!(
            "zerodrag_workspace_test_{}.csv",
            std::process::id()
        ));
        let mut csv = String::from("name,note,amount\n\"Smith, John\",\"say \"\"hi\"\"\",10\n");
        for i in 1..=205 {
            csv.push_str(&format!("row{i},ok,{i}\n"));
        }
        std::fs::write(&path, csv).expect("write temp csv");

        let path_str = path.to_str().unwrap();
        let roots = [std::env::temp_dir()];
        assert!(read_csv_under(path_str, 2, &[]).is_err());
        let limited = read_csv_under(path_str, 2, &roots).expect("read csv with limit 2");
        assert_eq!(limited["headers"], json!(["name", "note", "amount"]));
        assert_eq!(limited["rows"].as_array().unwrap().len(), 2);
        assert_eq!(
            limited["rows"][0],
            json!(["Smith, John", "say \"hi\"", "10"])
        );
        assert_eq!(limited["truncated"], true);

        let clamped = read_csv_under(path_str, 500, &roots).expect("read csv clamped to 200");
        assert_eq!(clamped["rows"].as_array().unwrap().len(), 200);
        assert_eq!(clamped["truncated"], true);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn office_read_csv_handles_missing_file() {
        let missing = if cfg!(windows) {
            "Z:\\nonexistent\\__zerodrag_missing__.csv"
        } else {
            "/nonexistent/__zerodrag_missing__.csv"
        };
        let err = office_read_csv(missing, 10).expect_err("missing file should error");
        assert!(err.contains("Failed to read CSV file"));
    }
}
