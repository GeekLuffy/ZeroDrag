use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use zerodrag_core::{
    AgentMode, SafetyDecision, SafetyGate, UiaProvider,
    fast_path::{format_action_command, try_resolve_local},
};
use zerodrag_win::hooks::SafetyHookState;
use zerodrag_win::input::WinInputInjector;
use zerodrag_win::uia::{WinUiaProvider, enumerate_visible_windows};

use crate::workspace;

/// Shared safety and mode context for MCP tool execution.
#[derive(Clone)]
pub struct McpContext {
    pub safety_state: Arc<SafetyHookState>,
    pub mode: AgentMode,
}

fn jsonrpc_ok(id: Value, result: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
    .to_string()
}

fn jsonrpc_error(id: Value, code: i64, message: impl Into<String>) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
    .to_string()
}

fn tool_text_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn tools_list_result() -> Value {
    json!({
        "tools": [
            {
                "name": "zerodrag_list_windows",
                "description": "Enumerate visible top-level Windows HWNDs with titles, process names, and bounds.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false
                }
            },
            {
                "name": "zerodrag_snapshot_uia",
                "description": "Capture sanitized UI Automation elements from the foreground Windows window.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false
                }
            },
            {
                "name": "zerodrag_fast_action",
                "description": "Execute a deterministic local command via ZeroDrag fast-path and SafetyGate without LLM calls.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "command": {
                            "type": "string",
                            "description": "Local command phrase (e.g. 'copy', 'scroll down', 'snap left', 'mute')."
                        }
                    },
                    "required": ["command"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": false,
                    "destructiveHint": true,
                    "idempotentHint": false,
                    "openWorldHint": false
                }
            },
            {
                "name": "office_read_csv",
                "description": "Read a local CSV file headlessly without opening Excel. Returns headers, up to 200 rows, and truncated flag.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to the local CSV file."
                        },
                        "max_rows": {
                            "type": "integer",
                            "description": "Maximum number of data rows to return (default 50, max 200)."
                        }
                    },
                    "required": ["path"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false
                }
            },
            {
                "name": "gmail_list_threads",
                "description": "List Gmail threads for the authenticated Google Workspace account (read-only).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "max_results": {
                            "type": "integer",
                            "description": "Maximum number of threads to return (default 20, clamped to 1..=100)."
                        }
                    },
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": true
                }
            },
            {
                "name": "gmail_get_message",
                "description": "Get metadata for a Gmail message by message ID (read-only).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "message_id": {
                            "type": "string",
                            "description": "Gmail message ID."
                        }
                    },
                    "required": ["message_id"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": true
                }
            },
            {
                "name": "gmail_create_draft",
                "description": "Create a Gmail draft (draft-only; never sends email automatically).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "to": {
                            "type": "string",
                            "description": "Recipient email address."
                        },
                        "subject": {
                            "type": "string",
                            "description": "Email subject line."
                        },
                        "body": {
                            "type": "string",
                            "description": "Plain-text email body."
                        }
                    },
                    "required": ["to", "subject", "body"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": false,
                    "destructiveHint": false,
                    "idempotentHint": false,
                    "openWorldHint": true
                }
            },
            {
                "name": "sheets_read_range",
                "description": "Read cell values from a Google Sheets A1 range.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "spreadsheet_id": {
                            "type": "string",
                            "description": "Google Sheets spreadsheet ID."
                        },
                        "range": {
                            "type": "string",
                            "description": "A1 notation range (e.g. 'Sheet1!A1:C10')."
                        }
                    },
                    "required": ["spreadsheet_id", "range"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": true
                }
            },
            {
                "name": "sheets_update_range",
                "description": "Update cell values in a Google Sheets A1 range using RAW input option.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "spreadsheet_id": {
                            "type": "string",
                            "description": "Google Sheets spreadsheet ID."
                        },
                        "range": {
                            "type": "string",
                            "description": "A1 notation range (e.g. 'Sheet1!A1:C2')."
                        },
                        "values": {
                            "type": "array",
                            "description": "2D array of cell values (rows of columns).",
                            "items": {
                                "type": "array",
                                "items": {}
                            }
                        }
                    },
                    "required": ["spreadsheet_id", "range", "values"],
                    "additionalProperties": false
                },
                "annotations": {
                    "readOnlyHint": false,
                    "destructiveHint": true,
                    "idempotentHint": true,
                    "openWorldHint": true
                }
            }
        ]
    })
}

/// Pure, unit-testable JSON-RPC 2.0 handler for synchronous MCP control/discovery methods.
pub fn handle_mcp_request(raw_line: &str) -> Option<String> {
    let req: Value = match serde_json::from_str(raw_line) {
        Ok(v) => v,
        Err(err) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                format!("Parse error: {err}"),
            ));
        }
    };

    let id = req.get("id").cloned();
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return id.map(|req_id| jsonrpc_error(req_id, -32600, "Invalid Request"));
    };

    if method == "notifications/initialized" {
        return None;
    }

    let req_id = id?;
    match method {
        "initialize" => Some(jsonrpc_ok(
            req_id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "zerodrag",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        )),
        "tools/list" => Some(jsonrpc_ok(req_id, tools_list_result())),
        _ => Some(jsonrpc_error(
            req_id,
            -32601,
            format!("Method not found: {method}"),
        )),
    }
}

fn excluded(window: &zerodrag_core::WindowInfo, apps: &[String]) -> bool {
    let process = window.process_name.to_lowercase();
    let title = window.title.to_lowercase();
    apps.iter().any(|app| {
        let key = app.trim().to_lowercase();
        !key.is_empty() && (process.contains(&key) || title.contains(&key))
    })
}

async fn visible_foreground(apps: &[String]) -> Option<isize> {
    tokio::task::spawn_blocking(enumerate_visible_windows)
        .await
        .ok()?
        .into_iter()
        .find(|w| w.is_foreground && w.hwnd != 0 && !excluded(w, apps))
        .map(|w| w.hwnd)
}

async fn execute_tool(name: &str, args: &Value, ctx: &McpContext) -> Result<Value, (i64, String)> {
    if ctx.safety_state.is_aborted() {
        return Ok(tool_text_result("Aborted".into(), true));
    }
    let cfg = crate::config::load_user_config();
    let read_only = matches!(
        name,
        "zerodrag_list_windows"
            | "zerodrag_snapshot_uia"
            | "office_read_csv"
            | "gmail_list_threads"
            | "gmail_get_message"
            | "sheets_read_range"
    );
    if !read_only && !matches!(ctx.mode, AgentMode::Drive | AgentMode::Background) {
        return Ok(tool_text_result(
            "This mode permits only read-only tools".into(),
            true,
        ));
    }
    if matches!(name, "gmail_create_draft" | "sheets_update_range")
        && !matches!(
            SafetyGate.evaluate_workspace_write(ctx.mode, cfg.permission_mode),
            SafetyDecision::Allow
        )
    {
        return Ok(tool_text_result(
            "Workspace write requires explicit approval".into(),
            true,
        ));
    }
    match name {
        "zerodrag_list_windows" => {
            let mut windows = tokio::task::spawn_blocking(enumerate_visible_windows)
                .await
                .map_err(|e| (-32603, format!("Window enumeration task failed: {e}")))?;
            windows.retain(|w| !excluded(w, &cfg.excluded_apps));
            let json_text = serde_json::to_string_pretty(&windows)
                .map_err(|e| (-32603, format!("Serialization failed: {e}")))?;
            Ok(tool_text_result(json_text, false))
        }
        "zerodrag_snapshot_uia" => {
            let Some(before) = visible_foreground(&cfg.excluded_apps).await else {
                return Ok(tool_text_result(
                    "Foreground unavailable or excluded".into(),
                    true,
                ));
            };
            let provider = match WinUiaProvider::new() {
                Ok(p) => p,
                Err(err) => return Ok(tool_text_result(err, true)),
            };
            match provider.snapshot_foreground().await {
                Ok(mut elements) => {
                    if visible_foreground(&cfg.excluded_apps).await != Some(before) {
                        return Ok(tool_text_result(
                            "Foreground changed or excluded".into(),
                            true,
                        ));
                    }
                    elements.retain(|e| !e.is_password);
                    let json_text = serde_json::to_string_pretty(&elements)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?;
                    Ok(tool_text_result(json_text, false))
                }
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "zerodrag_fast_action" => {
            let Some(command) = args.get("command").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'command' string argument".into(),
                    true,
                ));
            };
            let Some(plan) = try_resolve_local(command) else {
                return Ok(tool_text_result(
                    format!("Command not matched by local fast-path: {command}"),
                    true,
                ));
            };
            let (steps, done_summary) = plan.into_steps();
            if ctx.safety_state.is_aborted() {
                let msg = format!("Aborted: {}", ctx.safety_state.abort_message());
                crate::runtime::append_log(
                    "MCP",
                    &format!("blocked fast_action '{command}': {msg}"),
                );
                return Ok(tool_text_result(msg, true));
            }
            let gate = SafetyGate;
            for step in &steps {
                if let Err(reason) =
                    crate::runtime::check_fast_step_excluded(&step.command, &cfg.excluded_apps)
                {
                    let cmd_text = format_action_command(&step.command);
                    crate::runtime::append_log(
                        "MCP",
                        &format!("blocked fast_action '{cmd_text}': {reason}"),
                    );
                    return Ok(tool_text_result(
                        format!("Excluded app blocked '{cmd_text}': {reason}"),
                        true,
                    ));
                }
                match gate.evaluate_with_permission(ctx.mode, cfg.permission_mode, &step.command) {
                    SafetyDecision::Allow => {}
                    SafetyDecision::Block { reason } => {
                        let cmd_text = format_action_command(&step.command);
                        crate::runtime::append_log(
                            "MCP",
                            &format!("blocked fast_action '{cmd_text}': {reason}"),
                        );
                        return Ok(tool_text_result(
                            format!("SafetyGate blocked '{cmd_text}': {reason}"),
                            true,
                        ));
                    }
                    SafetyDecision::RequireConfirm { tier, reason } => {
                        let cmd_text = format_action_command(&step.command);
                        crate::runtime::append_log(
                            "MCP",
                            &format!(
                                "blocked unconfirmed {tier:?} fast_action '{cmd_text}': {reason}"
                            ),
                        );
                        return Ok(tool_text_result(
                            format!(
                                "SafetyGate refused unconfirmed {tier:?} action '{cmd_text}': {reason}"
                            ),
                            true,
                        ));
                    }
                }
            }
            let mut injector = WinInputInjector::new(Arc::clone(&ctx.safety_state))
                .with_background_mode(ctx.mode == AgentMode::Background);
            for step in steps {
                if ctx.safety_state.is_aborted() {
                    let cmd_text = format_action_command(&step.command);
                    let msg = format!("Aborted: {}", ctx.safety_state.abort_message());
                    crate::runtime::append_log(
                        "MCP",
                        &format!("blocked fast_action step '{cmd_text}': {msg}"),
                    );
                    return Ok(tool_text_result(msg, true));
                }
                let cmd_text = format_action_command(&step.command);
                if let Err(err) = injector.execute_local_step(&step).await {
                    crate::runtime::append_log(
                        "MCP",
                        &format!("failed fast_action step '{cmd_text}': {err}"),
                    );
                    return Ok(tool_text_result(format!("Execution failed: {err}"), true));
                }
                crate::runtime::append_log(
                    "MCP",
                    &format!("executed fast_action step '{cmd_text}'"),
                );
                if step.delay_ms > 0
                    && let Err(err) = injector.safe_delay(step.delay_ms).await
                {
                    return Ok(tool_text_result(err, true));
                }
            }
            Ok(tool_text_result(done_summary, false))
        }
        "office_read_csv" => {
            let Some(path) = args.get("path").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'path' string argument".into(),
                    true,
                ));
            };
            let max_rows = args.get("max_rows").and_then(Value::as_u64).unwrap_or(50) as usize;
            let path_owned = path.to_string();
            let result = tokio::task::spawn_blocking(move || {
                workspace::office_read_csv(&path_owned, max_rows)
            })
            .await
            .map_err(|e| (-32603, format!("CSV reader task failed: {e}")))?;
            match result {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "gmail_list_threads" => {
            let max_results = args
                .get("max_results")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .min(u32::MAX as u64) as u32;
            match workspace::gmail_list_threads(max_results).await {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "gmail_get_message" => {
            let Some(message_id) = args.get("message_id").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'message_id' string argument".into(),
                    true,
                ));
            };
            match workspace::gmail_get_message(message_id).await {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "gmail_create_draft" => {
            let Some(to) = args.get("to").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'to' string argument".into(),
                    true,
                ));
            };
            let Some(subject) = args.get("subject").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'subject' string argument".into(),
                    true,
                ));
            };
            let Some(body) = args.get("body").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'body' string argument".into(),
                    true,
                ));
            };
            match workspace::gmail_create_draft(to, subject, body).await {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "sheets_read_range" => {
            let Some(spreadsheet_id) = args.get("spreadsheet_id").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'spreadsheet_id' string argument".into(),
                    true,
                ));
            };
            let Some(range) = args.get("range").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'range' string argument".into(),
                    true,
                ));
            };
            match workspace::sheets_read_range(spreadsheet_id, range).await {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        "sheets_update_range" => {
            let Some(spreadsheet_id) = args.get("spreadsheet_id").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'spreadsheet_id' string argument".into(),
                    true,
                ));
            };
            let Some(range) = args.get("range").and_then(Value::as_str) else {
                return Ok(tool_text_result(
                    "Missing required 'range' string argument".into(),
                    true,
                ));
            };
            let Some(raw_rows) = args.get("values").and_then(Value::as_array) else {
                return Ok(tool_text_result(
                    "Missing required 'values' 2D array argument".into(),
                    true,
                ));
            };
            let mut values = Vec::with_capacity(raw_rows.len());
            for row in raw_rows {
                let Some(cols) = row.as_array() else {
                    return Ok(tool_text_result(
                        "Invalid 'values' argument: each row must be an array".into(),
                        true,
                    ));
                };
                values.push(cols.clone());
            }
            match workspace::sheets_update_range(spreadsheet_id, range, values).await {
                Ok(val) => Ok(tool_text_result(
                    serde_json::to_string_pretty(&val)
                        .map_err(|e| (-32603, format!("Serialization failed: {e}")))?,
                    false,
                )),
                Err(err) => Ok(tool_text_result(err, true)),
            }
        }
        _ => Err((-32602, format!("Unknown tool: {name}"))),
    }
}

async fn handle_mcp_line(raw_line: &str, ctx: &McpContext) -> Option<String> {
    if let Ok(req) = serde_json::from_str::<Value>(raw_line)
        && req.get("method").and_then(Value::as_str) == Some("tools/call")
    {
        let req_id = req.get("id")?.clone();
        let params = req.get("params").unwrap_or(&Value::Null);
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Some(jsonrpc_error(req_id, -32602, "Missing tool name"));
        };
        let args = params.get("arguments").unwrap_or(&Value::Null);
        let generation = ctx.safety_state.abort_gen();
        let result = execute_tool(name, args, ctx).await;
        if ctx.safety_state.is_aborted() || ctx.safety_state.abort_gen() != generation {
            return Some(jsonrpc_ok(req_id, tool_text_result("Aborted".into(), true)));
        }
        return match result {
            Ok(res) => Some(jsonrpc_ok(req_id, res)),
            Err((code, msg)) => Some(jsonrpc_error(req_id, code, msg)),
        };
    }
    handle_mcp_request(raw_line)
}

/// Runs the ZeroDrag MCP server over stdin/stdout using newline-delimited JSON-RPC 2.0.
pub async fn run_mcp_stdio(ctx: McpContext) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(e) => {
                crate::runtime::append_log("ERROR", &format!("MCP stdio read error: {e}"));
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_mcp_line(trimmed, &ctx).await
            && (stdout.write_all(reply.as_bytes()).await.is_err()
                || stdout.write_all(b"\n").await.is_err()
                || stdout.flush().await.is_err())
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_returns_protocol_and_server_info() {
        let resp =
            handle_mcp_request(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .expect("initialize should respond");
        let parsed: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(parsed["id"], 1);
        assert_eq!(parsed["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(parsed["result"]["serverInfo"]["name"], "zerodrag");
    }

    #[test]
    fn notifications_initialized_returns_none() {
        let resp = handle_mcp_request(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert!(resp.is_none());
    }

    #[test]
    fn tools_list_exposes_nine_tools() {
        let resp = handle_mcp_request(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
            .expect("tools/list should respond");
        let parsed: Value = serde_json::from_str(&resp).unwrap();
        let tools = parsed["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 9);
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(
            names,
            vec![
                "zerodrag_list_windows",
                "zerodrag_snapshot_uia",
                "zerodrag_fast_action",
                "office_read_csv",
                "gmail_list_threads",
                "gmail_get_message",
                "gmail_create_draft",
                "sheets_read_range",
                "sheets_update_range",
            ]
        );
    }

    #[test]
    fn unknown_method_returns_32601() {
        let resp = handle_mcp_request(r#"{"jsonrpc":"2.0","id":9,"method":"foo/bar"}"#)
            .expect("unknown method should respond");
        let parsed: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(parsed["error"]["code"], -32601);
        assert_eq!(parsed["id"], 9);
    }
}

fn merge_server(root: &mut Value, target: &str, exe: &str) -> Result<bool, String> {
    fn section<'a>(root: &'a mut Value, key: &str) -> Result<&'a mut Value, String> {
        let obj = root
            .as_object_mut()
            .ok_or("Expected a JSON object in MCP config")?;
        let entry = obj.entry(key).or_insert_with(|| json!({}));
        if !entry.is_object() {
            return Err(format!("Invalid MCP section {key}"));
        }
        Ok(entry)
    }
    let (servers, entry) = if target == "opencode" {
        let mcp = section(root, "mcp")?;
        let legacy = mcp.get("servers").is_none()
            && mcp
                .as_object()
                .unwrap()
                .values()
                .any(|v| v.get("type").is_some());
        let servers = if legacy || (cfg!(target_os = "linux") && mcp.get("servers").is_none()) {
            mcp
        } else {
            section(mcp, "servers")?
        };
        (servers, json!({"type":"local","command":[exe,"--mcp"]}))
    } else {
        (
            section(root, "mcpServers")?,
            json!({"command":exe,"args":["--mcp"]}),
        )
    };
    if let Some(existing) = servers.get("zerodrag") {
        if existing == &entry {
            return Ok(false);
        }
        return Err("A different ZeroDrag entry already exists. No changes made.".into());
    }
    servers["zerodrag"] = entry;
    Ok(true)
}

#[cfg(target_os = "linux")]
fn json_config(source: Option<&[u8]>, target: &str, exe: &str) -> Result<Option<Vec<u8>>, String> {
    let mut root = match source {
        None => json!({}),
        Some(raw) => serde_json::from_slice(raw)
            .map_err(|_| "Existing config is not plain JSON. Left it unchanged.")?,
    };
    if !merge_server(&mut root, target, exe)? {
        return Ok(None);
    }
    serde_json::to_vec_pretty(&root)
        .map(Some)
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn codex_config(raw: &[u8], exe: &str) -> Result<Option<Vec<u8>>, String> {
    // Append a new table without reformatting the user's comments or unrelated settings.
    let source = std::str::from_utf8(raw).map_err(|_| "Codex config must be UTF-8")?;
    let parse = |text: &str| {
        toml::from_str::<toml::Table>(text).map_err(|_| "Invalid Codex config. Left it unchanged.")
    };
    let root = parse(source)?;
    let command = toml::Value::String(exe.into());
    let args = toml::Value::Array(vec![toml::Value::String("--mcp".into())]);
    if let Some(entry) = root.get("mcp_servers").and_then(|s| s.get("zerodrag")) {
        if entry.get("command") == Some(&command) && entry.get("args") == Some(&args) {
            return Ok(None);
        }
        return Err("A different ZeroDrag entry already exists. No changes made.".into());
    }
    let updated = format!("{source}\n[mcp_servers.zerodrag]\ncommand = {command}\nargs = {args}\n");
    parse(&updated)?;
    Ok(Some(updated.into_bytes()))
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn codex_registration_preserves_comments_and_rejects_conflicts() {
    let original = b"# existing\nmodel = 'test'\n";
    let path = "/home/user/path with spaces/zerodrag";
    let out = codex_config(original, path).unwrap().unwrap();
    assert!(out.starts_with(original));
    assert!(codex_config(&out, path).unwrap().is_none());
    assert!(codex_config(&out, "another").is_err());
    assert!(codex_config(b"broken =", path).is_err());
}

fn register_file(path: &std::path::Path, target: &str, exe: &str) -> Result<(), String> {
    use std::fs;
    use std::io::Write;
    let read = || match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    let source = read()?;
    #[cfg(target_os = "linux")]
    if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink()) {
        return Err("MCP config is a symbolic link. Left it unchanged.".into());
    }
    #[cfg(target_os = "linux")]
    let bytes = if target == "codex" {
        codex_config(source.as_deref().unwrap_or_default(), exe)?
    } else {
        json_config(source.as_deref(), target, exe)?
    };
    #[cfg(target_os = "linux")]
    let Some(bytes) = bytes else { return Ok(()) };
    #[cfg(not(target_os = "linux"))]
    let has_bom = source
        .as_deref()
        .is_some_and(|b| b.starts_with(b"\xEF\xBB\xBF"));
    #[cfg(not(target_os = "linux"))]
    let mut root: Value = match &source {
        None => json!({}),
        Some(bytes) => {
            let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            serde_json::from_slice(trimmed)
                .map_err(|_| "Existing config is not plain JSON. Left it unchanged.")?
        }
    };
    #[cfg(not(target_os = "linux"))]
    if !merge_server(&mut root, target, exe)? {
        return Ok(());
    }
    let parent = path.parent().ok_or("Missing config directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".zerodrag-{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        #[cfg(not(target_os = "linux"))]
        let bytes = {
            let mut body = serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())?;
            if has_bom {
                let mut with_bom = Vec::with_capacity(body.len() + 3);
                with_bom.extend_from_slice(b"\xEF\xBB\xBF");
                with_bom.append(&mut body);
                with_bom
            } else {
                body
            }
        };
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        drop(file);
        if read()? != source {
            return Err("MCP config changed. Retry connect.".to_owned());
        }
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn connect(target: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe
        .to_str()
        .ok_or("Executable path must be valid Unicode")?;
    #[cfg(not(target_os = "linux"))]
    let path = match target {
        "claude-code" | "codex" => {
            let mut cmd =
                std::process::Command::new(if target == "codex" { "codex" } else { "claude" });
            cmd.args(["mcp", "add"]);
            if target == "claude-code" {
                cmd.args(["--scope", "user", "--transport", "stdio"]);
            }
            let status = cmd
                .args(["zerodrag", "--", exe, "--mcp"])
                .status()
                .map_err(|e| format!("Cannot start {target}: {e}"))?;
            return if status.success() {
                Ok(())
            } else {
                Err(format!("Registration failed: {status}"))
            };
        }
        "cursor" => ".cursor/mcp.json",
        "antigravity" => ".gemini/antigravity/mcp_config.json",
        "opencode" => ".config/opencode/opencode.json",
        _ => {
            return Err(
                "Usage: zerodrag connect <claude-code|codex|cursor|opencode|antigravity>".into(),
            );
        }
    };
    #[cfg(target_os = "linux")]
    let mut path = {
        crate::linux::client_path(
            target,
            &std::env::home_dir().ok_or("Missing home directory")?,
        )?
    };
    #[cfg(not(target_os = "linux"))]
    let mut path = std::env::home_dir()
        .ok_or("Missing home directory")?
        .join(path);
    if target == "opencode" && path.with_extension("jsonc").is_file() {
        if path.is_file() {
            return Err("Multiple OpenCode config files found. No changes made.".into());
        }
        path.set_extension("jsonc");
    }
    register_file(&path, target, exe)
}

#[test]
fn registration_preserves_other_servers_and_refuses_conflicts() {
    for target in ["cursor", "antigravity", "opencode"] {
        let mut cfg = json!({"settings":1,"mcpServers":{"other":{"command":"test"}}});
        assert!(merge_server(&mut cfg, target, "app path").unwrap());
        assert_eq!(cfg["mcpServers"]["other"]["command"], "test");
        assert_eq!(cfg["settings"], 1);
        assert!(!merge_server(&mut cfg, target, "app path").unwrap());
        assert!(merge_server(&mut cfg, target, "another path").is_err());
        if target == "opencode" {
            #[cfg(target_os = "linux")]
            assert_eq!(cfg["mcp"]["zerodrag"]["command"][1], "--mcp");
            #[cfg(not(target_os = "linux"))]
            assert_eq!(cfg["mcp"]["servers"]["zerodrag"]["command"][1], "--mcp");
        } else {
            assert_eq!(cfg["mcpServers"]["zerodrag"]["args"][0], "--mcp");
        }
    }
}

#[test]
fn connect_writes_only_the_requested_entry() {
    let dir = std::env::temp_dir().join(format!("zd-connect-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("mcp.json");
    std::fs::write(&path, r#"{"keep":42}"#).unwrap();
    register_file(&path, "cursor", "app path").unwrap();
    let original = std::fs::read(&path).unwrap();
    let obj: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(obj["keep"], 42);
    assert_eq!(obj["mcpServers"]["zerodrag"]["command"], "app path");
    assert!(register_file(&path, "cursor", "conflict").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[tokio::test]
async fn tools_refuse_abort_and_notifications_are_silent() {
    let mut ctx = McpContext {
        safety_state: SafetyHookState::new(),
        mode: AgentMode::Guide,
    };
    for method in ["initialize", "tools/list", "tools/call", "unknown"] {
        assert!(
            handle_mcp_line(&json!({"jsonrpc":"2.0","method":method}).to_string(), &ctx)
                .await
                .is_none()
        );
    }
    for mode in [AgentMode::Guide, AgentMode::DryRun] {
        ctx.mode = mode;
        for name in [
            "gmail_create_draft",
            "sheets_update_range",
            "zerodrag_fast_action",
        ] {
            let v = execute_tool(name, &Value::Null, &ctx).await.unwrap();
            assert!(v.to_string().contains("read-only"));
        }
    }
    ctx.mode = AgentMode::Drive;
    ctx.safety_state
        .abort_with(zerodrag_win::hooks::AbortReason::StopRequested);
    for tool in tools_list_result()["tools"].as_array().unwrap() {
        let v = execute_tool(tool["name"].as_str().unwrap(), &Value::Null, &ctx)
            .await
            .unwrap();
        assert!(v.to_string().contains("Aborted"));
    }
}

#[test]
fn all_mcp_tools_declare_explicit_annotation_hints() {
    let tools = tools_list_result();
    let arr = tools["tools"].as_array().unwrap();
    assert_eq!(arr.len(), 9);
    for tool in arr {
        let name = tool["name"].as_str().unwrap();
        let ann = tool
            .get("annotations")
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("tool {name} missing annotations"));
        for hint in [
            "readOnlyHint",
            "destructiveHint",
            "idempotentHint",
            "openWorldHint",
        ] {
            assert!(
                ann.get(hint).and_then(Value::as_bool).is_some(),
                "tool {name} missing boolean {hint}"
            );
        }
    }
}
