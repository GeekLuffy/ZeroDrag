use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ReadinessReport {
    pub version: String,
    pub config_path: Option<String>,
    pub routines_count: usize,
    pub gemini_key_present: bool,
    pub mic_status: String,
    pub ollama_reachable: bool,
    pub lmstudio_reachable: bool,
    pub problems: Vec<String>,
}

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

pub async fn run_doctor() -> ReadinessReport {
    let mut problems = Vec::new();
    let cfg_path = crate::config::default_config_path();
    let routines_count = crate::config::load_routines().len();
    let gemini_key_present = zerodrag_win::vault::read_secret("gemini", "default")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    if !gemini_key_present {
        problems.push("No Gemini API key stored in Windows Credential Manager (Ctrl+3).".into());
    }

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
