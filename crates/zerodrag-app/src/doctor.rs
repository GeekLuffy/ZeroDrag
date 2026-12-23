use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use zerodrag_llm::gemini::{
    Content, DEFAULT_GEMINI_MODEL, GeminiClient, GenerateContentRequest, GenerationConfig, Part,
};

#[derive(Debug, Clone, Serialize)]
pub struct ReadinessReport {
    pub version: String,
    pub config_path: Option<String>,
    pub routines_count: usize,
    pub gemini_key_present: bool,
    pub gemini_ping_status: String,
    pub mic_status: String,
    pub ollama_reachable: bool,
    pub lmstudio_reachable: bool,
    pub problems: Vec<String>,
}

#[cfg(not(target_os = "linux"))]
pub fn default_readiness_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    if appdata.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(appdata)
            .join("ZeroDrag")
            .join("readiness.json"),
    )
}
#[cfg(target_os = "linux")]
pub fn default_readiness_path() -> Option<PathBuf> {
    crate::linux::config_dir().map(|p| p.join("readiness.json"))
}

fn probe_microphone_bounded() -> String {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    if let Err(err) = std::thread::Builder::new()
        .name("zerodrag-doctor-mic".into())
        .spawn(move || {
            let res = zerodrag_win::audio::WasapiCapture::open(
                zerodrag_win::audio::AudioConfig::default(),
            )
            .map(|_| ());
            let _ = tx.send(res);
        })
    {
        return format!("unavailable: failed to spawn probe thread: {err}");
    }
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => "ok".to_string(),
        Ok(Err(e)) => format!("unavailable: {e}"),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => "timed out (5s)".to_string(),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            "unavailable: probe thread disconnected".to_string()
        }
    }
}

async fn probe_local_models(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .no_proxy()
        .build()
    else {
        return false;
    };
    matches!(client.get(url).send().await, Ok(resp) if resp.status().is_success())
}

async fn probe_gemini_ping(api_key: &str) -> Result<u128, String> {
    let client = GeminiClient::new(api_key, DEFAULT_GEMINI_MODEL).map_err(|e| e.to_string())?;
    let req = GenerateContentRequest {
        contents: vec![Content::user(vec![Part::text("ping")])],
        system_instruction: None,
        generation_config: Some(GenerationConfig {
            thinking_config: None,
            temperature: Some(0.0),
            max_output_tokens: Some(20),
        }),
    };
    let t0 = std::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = client
            .stream_generate(&req)
            .await
            .map_err(|e| e.to_string())?;
        while let Some(chunk) = stream.next().await {
            chunk.map_err(|e| e.to_string())?;
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "ping timed out after 5s".to_string())??;
    Ok(t0.elapsed().as_millis())
}

pub async fn run_doctor() -> ReadinessReport {
    let mut problems = Vec::new();
    #[cfg(target_os = "linux")]
    crate::linux::diagnostics(&mut problems);
    let cfg_path = crate::config::default_config_path();
    let routines_count = crate::config::load_routines().len();
    let gemini_key = zerodrag_win::vault::read_secret("gemini", "default")
        .ok()
        .filter(|k| !k.trim().is_empty());
    let gemini_key_present = gemini_key.is_some();
    let gemini_ping_status = if let Some(ref key) = gemini_key {
        match probe_gemini_ping(key).await {
            Ok(ms) => format!("ok ({ms}ms)"),
            Err(err) => {
                let msg = crate::planner::friendly_api_error(&err);
                problems.push(format!("Gemini ping check: {msg}"));
                msg
            }
        }
    } else {
        #[cfg(target_os = "linux")]
        problems.push("No Gemini key available. Check Secret Service and Ctrl+3.".into());
        #[cfg(not(target_os = "linux"))]
        problems.push("No Gemini API key stored in Windows Credential Manager (Ctrl+3).".into());
        "skipped (no key)".to_string()
    };

    let mic_status = tokio::task::spawn_blocking(probe_microphone_bounded)
        .await
        .unwrap_or_else(|e| format!("unavailable: probe task failed: {e}"));
    if mic_status != "ok" {
        problems.push(format!("Microphone check: {mic_status}"));
    }

    let ollama_reachable = probe_local_models("http://127.0.0.1:11434/v1/models").await;
    let lmstudio_reachable = probe_local_models("http://127.0.0.1:1234/v1/models").await;

    let report = ReadinessReport {
        version: crate::updater::CURRENT_VERSION.to_string(),
        config_path: cfg_path.map(|p| p.to_string_lossy().to_string()),
        routines_count,
        gemini_key_present,
        gemini_ping_status,
        mic_status,
        ollama_reachable,
        lmstudio_reachable,
        problems,
    };

    if let Some(path) = default_readiness_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&report) {
            let _ = std::fs::write(&path, json);
        }
    }

    report
}
