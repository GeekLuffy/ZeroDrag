use serde_json::Value;
use zerodrag_llm::{ProviderKind, default_presets};

fn endpoint(kind: &ProviderKind, base: Option<&str>) -> Result<(String, bool), String> {
    let preset = default_presets()
        .into_iter()
        .find(|p| &p.kind == kind)
        .ok_or("Provider has no discovery preset")?;
    let root = base
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&preset.default_base_url)
        .trim_end_matches('/');
    let url = reqwest::Url::parse(root).map_err(|_| "Invalid server URL")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use a plain base URL without credentials or query parameters".into());
    }
    if root != preset.default_base_url.trim_end_matches('/')
        && !(matches!(url.scheme(), "http" | "https")
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            && !preset.requires_key)
    {
        return Err("Use the provider default or a local server for discovery. Custom servers accept manual model IDs.".into());
    }
    let path = if *kind == ProviderKind::Ollama {
        format!("{}/api/tags", root.strip_suffix("/v1").unwrap_or(root))
    } else if *kind == ProviderKind::LmStudio && url.path() == "/" {
        format!("{root}/v1/models")
    } else {
        format!("{root}/models")
    };
    Ok((path, preset.requires_key))
}

fn parse_page(body: &Value, kind: &ProviderKind) -> Result<(Vec<String>, Option<String>), String> {
    let items = body
        .get("models")
        .or_else(|| body.get("data"))
        .and_then(Value::as_array)
        .ok_or("No model list in response")?;
    let ids = items
        .iter()
        .filter(|item| {
            *kind != ProviderKind::Gemini
                || item["supportedGenerationMethods"]
                    .as_array()
                    .is_none_or(|methods| methods.iter().any(|v| v == "generateContent"))
        })
        .filter_map(|item| {
            item["id"]
                .as_str()
                .or_else(|| item["name"].as_str())
                .or_else(|| item["model"].as_str())
        })
        .map(|s| {
            if *kind == ProviderKind::Gemini {
                s.trim_start_matches("models/")
            } else {
                s
            }
        })
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
        .map(str::to_owned)
        .collect();
    let cursor = match kind {
        ProviderKind::Gemini => body["nextPageToken"].as_str(),
        ProviderKind::Anthropic if body["has_more"] == true => body["last_id"].as_str(),
        _ => None,
    };
    Ok((ids, cursor.filter(|s| !s.is_empty()).map(str::to_owned)))
}

pub async fn list(kind: ProviderKind, base: Option<&str>) -> Result<Vec<String>, String> {
    let (url, needs_key) = endpoint(&kind, base)?;
    let key = if needs_key {
        Some(
            zerodrag_win::vault::read_secret(crate::provider_vault_id(&kind), "default")
                .map_err(|_| "Save the provider key first")?,
        )
    } else {
        None
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|_| "Cannot initialize model discovery")?;
    let mut ids = std::collections::BTreeSet::new();
    let mut cursor = None::<String>;
    for _ in 0..20 {
        let mut req = client.get(&url);
        if let Some(key) = &key {
            req = match kind {
                ProviderKind::Gemini => req
                    .header("x-goog-api-key", key)
                    .query(&[("pageSize", "100")]),
                ProviderKind::Anthropic => req
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01"),
                _ => req.bearer_auth(key),
            };
        }
        if let Some(token) = &cursor {
            req = req.query(&[(
                if kind == ProviderKind::Gemini {
                    "pageToken"
                } else {
                    "after_id"
                },
                token,
            )]);
        }
        let mut res = req
            .send()
            .await
            .map_err(|_| "Model server unavailable. Check the endpoint and connection.")?;
        if !res.status().is_success() {
            return Err(format!(
                "Model discovery returned HTTP {}",
                res.status().as_u16()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| "Incomplete model list")? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err("Model response too large".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let (page, next) = parse_page(
            &serde_json::from_slice(&bytes).map_err(|_| "Invalid model list")?,
            &kind,
        )?;
        ids.extend(page);
        if next.is_none() {
            return Ok(ids.into_iter().collect());
        }
        if next == cursor {
            break;
        }
        cursor = next;
    }
    Err("Model list exceeded pagination limit".into())
}

#[test]
fn discovery_formats_and_destinations() {
    use ProviderKind::*;
    use serde_json::json;
    assert_eq!(
        endpoint(&Ollama, None).unwrap(),
        ("http://127.0.0.1:11434/api/tags".into(), false)
    );
    assert_eq!(
        endpoint(&LmStudio, Some("http://localhost:1234"))
            .unwrap()
            .0,
        "http://localhost:1234/v1/models"
    );
    assert!(endpoint(&Gemini, Some("https://example.org")).is_err());
    assert!(endpoint(&Ollama, Some("http://localhost.example.org")).is_err());
    assert_eq!(
        parse_page(&json!({"data":[{"id":"lab/model"}]}), &LmStudio)
            .unwrap()
            .0,
        ["lab/model"]
    );
    assert_eq!(
        parse_page(&json!({"models":[{"name":"tiny:1b"}]}), &Ollama)
            .unwrap()
            .0,
        ["tiny:1b"]
    );
    let page = json!({"models":[{"name":"models/a","supportedGenerationMethods":["generateContent"]},{"name":"models/b","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"c"});
    assert_eq!(
        parse_page(&page, &Gemini).unwrap(),
        (vec!["a".into()], Some("c".into()))
    );
}

#[tokio::test]
async fn local_discovery_round_trip() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for (kind, path, body) in [
        (
            ProviderKind::Ollama,
            "/api/tags",
            r#"{"models":[{"name":"local"}]}"#,
        ),
        (
            ProviderKind::LmStudio,
            "/v1/models",
            r#"{"data":[{"id":"local"}]}"#,
        ),
    ] {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", socket.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = socket.accept().await.unwrap();
            let mut req = Vec::new();
            while !req.ends_with(b"\r\n\r\n") && req.len() < 8192 {
                req.push(stream.read_u8().await.unwrap());
            }
            let req = String::from_utf8(req).unwrap();
            assert!(req.starts_with(&format!("GET {path} HTTP/")));
            assert!(!req.to_lowercase().contains("authorization:"));
            let res = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(res.as_bytes()).await.unwrap();
        });
        assert_eq!(list(kind, Some(&base)).await.unwrap(), ["local"]);
        server.await.unwrap();
    }
}
