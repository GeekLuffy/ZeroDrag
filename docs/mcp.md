# ZeroDrag MCP Server Setup Guide

ZeroDrag includes a built-in Model Context Protocol (MCP) server over stdio JSON-RPC (`zerodrag --mcp`). Every tool call shares ZeroDrag's live **`Esc × 2`** emergency kill switch, `excluded_apps` privacy rules, and `SafetyGate` risk checks.

## One-Command Registration

On Windows and Linux, ZeroDrag can register itself automatically for supported clients:

```sh
zerodrag connect claude-code
zerodrag connect codex
zerodrag connect cursor
zerodrag connect opencode
zerodrag connect antigravity
```

## Manual Client Configuration

Replace `C:\\path\\to\\zerodrag.exe` with the full path to your `zerodrag.exe` binary (or `/usr/bin/zerodrag` / `/path/to/zerodrag-linux-x86_64` on Linux).

### Claude Desktop

Add ZeroDrag to `%APPDATA%\Claude\claude_desktop_config.json` (restart Claude Desktop after saving):

```json
{
  "mcpServers": {
    "zerodrag": {
      "command": "C:\\path\\to\\zerodrag.exe",
      "args": ["--mcp"]
    }
  }
}
```

### Cursor

Add ZeroDrag to `~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (project-scoped):

```json
{
  "mcpServers": {
    "zerodrag": {
      "command": "C:\\path\\to\\zerodrag.exe",
      "args": ["--mcp"]
    }
  }
}
```

### VS Code

Add ZeroDrag to `.vscode/mcp.json` in your workspace (or user-level MCP settings):

```json
{
  "servers": {
    "zerodrag": {
      "type": "stdio",
      "command": "C:\\path\\to\\zerodrag.exe",
      "args": ["--mcp"]
    }
  }
}
```

### Execution Mode Override (Optional)

By default, MCP runs in `Background` mode when `background_mode` is enabled in `config.json`, or `Guide` (read-only) otherwise. On Linux (or headless Xvfb setups), pass `ZERODRAG_MCP_MODE=drive` to enable pointer/keyboard/window input injection while keeping `SafetyGate` active:

```json
{
  "mcpServers": {
    "zerodrag": {
      "command": "/usr/bin/zerodrag",
      "args": ["--mcp"],
      "env": {
        "ZERODRAG_MCP_MODE": "drive"
      }
    }
  }
}
```

## Exposed MCP Tools

Verified against [`crates/zerodrag-app/src/mcp.rs`](../crates/zerodrag-app/src/mcp.rs):

| Tool | Required Arguments | Optional Arguments | Description |
| :--- | :--- | :--- | :--- |
| `zerodrag_list_windows` | *(none)* | *(none)* | Enumerate visible top-level windows with titles, process names, and bounds (excluded apps filtered out). |
| `zerodrag_snapshot_uia` | *(none)* | *(none)* | Capture sanitized UI Automation / AT-SPI2 elements from the foreground window (password fields stripped). |
| `zerodrag_fast_action` | `command` (`string`) | *(none)* | Execute a deterministic local fast-path command (e.g. `"copy"`, `"scroll down"`, `"snap left"`, `"mute"`, `"click 640 360"`) through `SafetyGate` with zero LLM calls. |
| `office_read_csv` | `path` (`string`) | `max_rows` (`integer`, default `50`, max `200`) | Read a local CSV file headlessly without opening Excel; returns headers, rows, and a `truncated` flag. |
| `gmail_list_threads` | *(none)* | `max_results` (`integer`, default `20`, `1..=100`) | List Gmail threads for the authenticated Google Workspace account (read-only). |
| `gmail_get_message` | `message_id` (`string`) | *(none)* | Fetch metadata for a Gmail message by ID (read-only). |
| `gmail_create_draft` | `to` (`string`), `subject` (`string`), `body` (`string`) | *(none)* | Create a Gmail draft (strictly draft-only; never auto-sends). |
| `sheets_read_range` | `spreadsheet_id` (`string`), `range` (`string`) | *(none)* | Read cell values from a Google Sheets A1 range (e.g. `"Sheet1!A1:C10"`). |
| `sheets_update_range` | `spreadsheet_id` (`string`), `range` (`string`), `values` (`array<array>`) | *(none)* | Update cell values in a Google Sheets A1 range using RAW input mode. |

## Quick Example Prompts

Once connected in Claude Desktop, Cursor, or VS Code, try:

1. **Inspect open desktop windows:**
   > "Use `zerodrag_list_windows` to show which apps are open and which window is currently in the foreground."
2. **Read sanitized controls on the active window:**
   > "Call `zerodrag_snapshot_uia` on the active window and list the enabled buttons and text fields."
3. **Run an instant local desktop action:**
   > "Use `zerodrag_fast_action` with `command: \"snap left\"` to snap the active window to the left half of the screen, then `command: \"mute\"` to mute audio."
4. **Analyze a local CSV without launching Excel:**
   > "Call `office_read_csv` on `C:\\Users\\me\\Documents\\metrics.csv` with `max_rows: 100` and summarize the trends."
