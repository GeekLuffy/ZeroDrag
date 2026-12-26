use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn extract_quoted_args(haystack: &str, needle: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = haystack;
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        let mut chars = after.chars();
        if let Some(quote) = chars.next()
            && (quote == '"' || quote == '\'')
        {
            let value_start = &after[quote.len_utf8()..];
            if let Some(end) = value_start.find(quote) {
                found.insert(value_start[..end].to_string());
            }
        }
        rest = after;
    }
    found
}

#[test]
fn every_get_element_by_id_exists_in_index_html() {
    let html = read_repo_file("ui/index.html");
    let js = read_repo_file("ui/app.js");

    let referenced_ids = extract_quoted_args(&js, "getElementById(");
    assert!(
        !referenced_ids.is_empty(),
        "expected getElementById calls in ui/app.js"
    );

    let missing: Vec<String> = referenced_ids
        .into_iter()
        .filter(|id| {
            !html.contains(&format!("id=\"{id}\"")) && !html.contains(&format!("id='{id}'"))
        })
        .collect();

    assert!(
        missing.is_empty(),
        "ui/app.js references DOM IDs missing from ui/index.html: {missing:?}"
    );
}

#[test]
fn default_mode_is_drive_across_html_js_and_rust() {
    let html = read_repo_file("ui/index.html");
    let js = read_repo_file("ui/app.js");
    let main_rs = read_repo_file("crates/zerodrag-app/src/main.rs");

    assert!(
        html.contains("class=\"seg-btn active\" data-mode=\"Drive\""),
        "ui/index.html should mark Drive segmented button as active by default"
    );
    assert!(
        js.contains("mode: \"Drive\""),
        "ui/app.js initial state should default mode to \"Drive\""
    );
    assert!(
        main_rs.contains("\"Drive\".to_string()"),
        "crates/zerodrag-app/src/main.rs should initialize active_mode to \"Drive\""
    );
}

#[test]
fn brand_logo_and_multires_ico_are_valid() {
    let html = read_repo_file("ui/index.html");
    let build_rs = read_repo_file("crates/zerodrag-app/build.rs");

    assert!(
        html.contains("logo.svg"),
        "ui/index.html should reference logo.svg"
    );
    assert!(
        !html.contains(">ZD<"),
        "ui/index.html should not contain legacy >ZD< placeholder"
    );
    assert!(
        repo_root().join("ui/logo.svg").is_file(),
        "ui/logo.svg must exist"
    );
    assert!(
        repo_root().join("assets/zerodrag-logo.svg").is_file(),
        "assets/zerodrag-logo.svg must exist"
    );
    assert!(
        build_rs.contains("cargo:rerun-if-changed=icons/icon.ico"),
        "build.rs must rerun when icons/icon.ico changes"
    );

    let ico_path = repo_root().join("crates/zerodrag-app/icons/icon.ico");
    let ico = fs::read(&ico_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", ico_path.display()));
    assert!(ico.len() >= 22, "icon.ico too small");
    assert_eq!(&ico[0..4], &[0x00, 0x00, 0x01, 0x00], "invalid ICO header");

    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(count >= 4, "expected >= 4 icon entries, got {count}");
    assert!(ico.len() >= 6 + count * 16, "truncated ICO directory");

    let has_256 = (0..count).any(|i| {
        let base = 6 + i * 16;
        ico[base] == 0 && ico[base + 1] == 0
    });
    assert!(has_256, "icon.ico must include a 256x256 frame");
}

#[test]
fn hud_mode_and_light_theme_styles_present() {
    let css = read_repo_file("ui/styles.css");

    assert!(
        css.contains("body.hud-mode"),
        "ui/styles.css must define compact HUD mode styles"
    );
    assert!(
        css.contains("[data-theme=\"light\"]"),
        "ui/styles.css must define light theme contrast overrides"
    );
}

#[test]
fn tauri_window_defaults_are_compact_and_unmaximized() {
    let raw = read_repo_file("crates/zerodrag-app/tauri.conf.json");
    let json: serde_json::Value =
        serde_json::from_str(&raw).expect("tauri.conf.json must be valid JSON");
    let win = &json["app"]["windows"][0];

    assert_eq!(win["maximized"].as_bool(), Some(false));
    assert_eq!(win["center"].as_bool(), Some(true));
    assert!(win["width"].as_u64().unwrap_or(u64::MAX) < 1000);
    assert!(win["height"].as_u64().unwrap_or(u64::MAX) < 700);
}

#[test]
fn dynamic_island_and_tray_config_are_valid() {
    let island_html = read_repo_file("ui/island.html");
    let island_js = read_repo_file("ui/island.js");
    for id in extract_quoted_args(&island_js, "getElementById(") {
        assert!(
            island_html.contains(&format!("id=\"{id}\""))
                || island_html.contains(&format!("id='{id}'")),
            "ui/island.js references missing DOM id \"{id}\" in ui/island.html"
        );
    }

    let conf_raw = read_repo_file("crates/zerodrag-app/tauri.conf.json");
    let conf: serde_json::Value =
        serde_json::from_str(&conf_raw).expect("tauri.conf.json must be valid JSON");
    let windows = conf["app"]["windows"]
        .as_array()
        .expect("windows must be array");
    let island = windows
        .iter()
        .find(|w| w["label"].as_str() == Some("island"))
        .expect("tauri.conf.json must define island window");
    assert_eq!(island["visible"].as_bool(), Some(false));
    assert_eq!(island["alwaysOnTop"].as_bool(), Some(true));
    assert_eq!(island["focus"].as_bool(), Some(false));
    assert_eq!(island["skipTaskbar"].as_bool(), Some(true));

    let cargo_toml = read_repo_file("crates/zerodrag-app/Cargo.toml");
    assert!(
        cargo_toml.contains("\"tray-icon\""),
        "zerodrag-app Cargo.toml must enable tauri tray-icon feature"
    );
}

#[test]
fn version_matches_across_cargo_tauri_and_ui() {
    let cargo = read_repo_file("Cargo.toml");
    let tauri_raw = read_repo_file("crates/zerodrag-app/tauri.conf.json");
    let html = read_repo_file("ui/index.html");
    let changelog = read_repo_file("CHANGELOG.md");

    let tauri: serde_json::Value =
        serde_json::from_str(&tauri_raw).expect("tauri.conf.json must be valid JSON");
    let ver = tauri["version"]
        .as_str()
        .expect("tauri.conf.json must define string version");

    assert!(
        cargo.contains(&format!("version = \"{ver}\"")),
        "Cargo.toml workspace version must match tauri.conf.json ({ver})"
    );
    assert!(
        html.contains(&format!("Version {ver}")),
        "ui/index.html brand menu must show Version {ver}"
    );
    assert!(
        html.contains(&format!(">v{ver}<")),
        "ui/index.html update status must show v{ver}"
    );
    assert!(
        changelog.contains(&format!("## [{ver}]")),
        "CHANGELOG.md must contain section for {ver}"
    );
}

#[test]
fn update_toast_and_island_confirm_are_wired() {
    let html = read_repo_file("ui/index.html");
    let css = read_repo_file("ui/styles.css");
    let app_js = read_repo_file("ui/app.js");
    let island_html = read_repo_file("ui/island.html");
    let island_js = read_repo_file("ui/island.js");
    let conf_raw = read_repo_file("crates/zerodrag-app/tauri.conf.json");
    let conf: serde_json::Value =
        serde_json::from_str(&conf_raw).expect("tauri.conf.json must be valid JSON");

    // Toast markup, HUD suppression, and update command hooks.
    assert!(html.contains("id=\"updateToast\""));
    assert!(html.contains("role=\"status\""));
    assert!(css.contains("body.hud-mode .update-toast"));
    assert!(app_js.contains("currentUpdateTag"));
    for cmd in ["check_for_update", "install_update", "open_release_url"] {
        assert!(
            app_js.contains(&format!("\"{cmd}\"")),
            "ui/app.js should invoke {cmd}"
        );
    }

    // Island window flags & inline Allow/Deny controls.
    let island = conf["app"]["windows"]
        .as_array()
        .expect("windows must be array")
        .iter()
        .find(|w| w["label"].as_str() == Some("island"))
        .expect("island window missing");
    assert_eq!(island["url"].as_str(), Some("island.html"));
    assert_eq!(island["decorations"].as_bool(), Some(false));
    assert_eq!(island["transparent"].as_bool(), Some(true));
    assert!(island_html.contains("logo.svg") && island_html.contains("island.js"));
    assert!(island_js.contains("APPROVE_SETTLE_MS"));
    for ev in ["confirm", "status", "executed", "error", "aborted"] {
        assert!(
            island_js.contains(&format!("\"{ev}\"")),
            "ui/island.js should handle event kind {ev}"
        );
    }
}

#[test]
fn settings_permissions_routines_and_privacy_are_wired() {
    let html = read_repo_file("ui/index.html");
    let css = read_repo_file("ui/styles.css");

    assert!(html.contains("id=\"permissionModeGroup\""));
    assert!(html.contains("role=\"radiogroup\""));
    for perm in ["request_review", "auto", "turbo"] {
        assert!(
            html.contains(&format!("data-perm=\"{perm}\"")),
            "missing permission option {perm}"
        );
    }
    assert!(html.contains("id=\"routineList\"") && html.contains("id=\"refreshRoutinesBtn\""));
    assert!(css.contains(".routine-list"));
    assert!(html.contains("data-settings-tab=\"privacy\""));
    assert!(html.contains("data-settings-pane=\"privacy\""));
    for id in [
        "cfgPrivateCapture",
        "cfgExcludedApps",
        "cfgAppNotes",
        "cfgCustomAliases",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "missing #{id}");
    }
}

#[test]
fn every_invoke_command_is_registered_in_main() {
    let main_rs = read_repo_file("crates/zerodrag-app/src/main.rs");
    let app_js = read_repo_file("ui/app.js");
    let island_js = read_repo_file("ui/island.js");

    let start = main_rs
        .find("tauri::generate_handler![")
        .expect("missing tauri::generate_handler! in main.rs");
    let rest = &main_rs[start + "tauri::generate_handler![".len()..];
    let end = rest.find(']').expect("unterminated generate_handler!");
    let handlers: BTreeSet<String> = rest[..end]
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut invokes = extract_quoted_args(&app_js, "invoke(");
    invokes.extend(extract_quoted_args(&island_js, "invoke("));
    assert!(!invokes.is_empty(), "expected invoke() calls in UI JS");

    let missing: Vec<String> = invokes
        .into_iter()
        .filter(|cmd| !handlers.contains(cmd))
        .collect();
    assert!(
        missing.is_empty(),
        "UI invokes unregistered Tauri commands: {missing:?}"
    );
}

#[test]
fn pending_action_ids_are_tracked_across_rust_and_ui() {
    let main_rs = read_repo_file("crates/zerodrag-app/src/main.rs");
    let app_js = read_repo_file("ui/app.js");
    let island_js = read_repo_file("ui/island.js");

    assert!(
        main_rs.contains("struct PendingAction"),
        "main.rs must define struct PendingAction"
    );
    for (name, src) in [("ui/app.js", app_js), ("ui/island.js", island_js)] {
        assert!(
            src.contains("invoke(\"approve_pending_action\", { actionId })"),
            "{name} must pass actionId when invoking approve_pending_action"
        );
        assert!(
            src.contains("invoke(\"reject_pending_action\", { actionId })"),
            "{name} must pass actionId when invoking reject_pending_action"
        );
    }
}

#[test]
fn theme_studio_accents_typography_and_island_sync_are_wired() {
    let html = read_repo_file("ui/index.html");
    let css = read_repo_file("ui/styles.css");
    let app_js = read_repo_file("ui/app.js");
    let island_html = read_repo_file("ui/island.html");
    let island_js = read_repo_file("ui/island.js");

    for skin in ["system", "dark", "light", "oled", "slate", "paper"] {
        assert!(
            html.contains(&format!("data-skin=\"{skin}\"")),
            "ui/index.html missing theme skin {skin}"
        );
    }
    for accent in [
        "default", "blue", "amber", "emerald", "violet", "rose", "cyan", "teal",
    ] {
        assert!(
            html.contains(&format!("data-accent=\"{accent}\"")),
            "ui/index.html missing accent swatch {accent}"
        );
    }
    assert!(html.contains("id=\"customAccentInput\""));
    assert!(html.contains("id=\"customAccentHex\""));
    for group in [
        "fontGroup",
        "radiusGroup",
        "dockStyleGroup",
        "islandPosGroup",
        "islandSizeGroup",
    ] {
        assert!(
            html.contains(&format!("id=\"{group}\"")),
            "ui/index.html missing control group {group}"
        );
    }
    for selector in [
        "[data-skin=\"oled\"]",
        "[data-skin=\"slate\"]",
        "[data-skin=\"paper\"]",
        "[data-font=\"mono\"]",
        "[data-radius=\"sharp\"]",
        "[data-dock=\"hidden\"]",
    ] {
        assert!(css.contains(selector), "ui/styles.css missing {selector}");
    }
    assert!(app_js.contains("sync_island_appearance"));
    assert!(island_html.contains("borderShimmer"));
    assert!(island_html.contains("[data-size=\"compact\"]"));
    assert!(island_html.contains("[data-size=\"mini\"]"));
    assert!(html.contains("data-island-size=\"mini\""));
    assert!(island_js.contains("zerodrag://island-appearance"));
}

#[test]
fn onboarding_api_key_help_button_and_provider_links_are_wired() {
    let html = read_repo_file("ui/index.html");
    let app_js = read_repo_file("ui/app.js");

    assert!(
        !app_js.contains("save_provider_key\", { provider, apiKey }"),
        "onboarding must pass `key` (not `apiKey`) to save_provider_key"
    );
    assert!(app_js.contains("invoke(\"save_provider_key\", { provider, key: apiKey })"));
    assert!(html.contains("id=\"commandHelpBtn\""));
    assert!(html.contains("id=\"providerKeyLinkBtn\""));
    assert!(html.contains("id=\"onbGetKeyLinkBtn\""));
    assert!(app_js.contains("invoke(\"open_provider_url\", { url })"));
}
