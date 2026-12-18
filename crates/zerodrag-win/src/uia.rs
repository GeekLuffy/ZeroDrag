use async_trait::async_trait;
use std::sync::mpsc;
use tokio::sync::oneshot;
use zerodrag_core::{UiElement, UiaProvider};

/// Maximum number of UI Automation elements collected per foreground snapshot.
const MAX_UIA_ELEMENTS: usize = 512;

/// Maximum tree traversal depth when walking cached UI Automation children.
const MAX_UIA_DEPTH: usize = 24;

/// Sanitizes a single UI Automation element, replacing password names/values
/// with `"[REDACTED]"`.
pub fn sanitize_ui_element(mut element: UiElement) -> UiElement {
    if element.is_password {
        element.name = "[REDACTED]".to_string();
    }
    element
}

/// Sanitizes a list of UI Automation elements in place of raw password strings.
pub fn sanitize_ui_elements(elements: Vec<UiElement>) -> Vec<UiElement> {
    elements.into_iter().map(sanitize_ui_element).collect()
}

enum UiaCommand {
    SnapshotForeground(oneshot::Sender<Result<Vec<UiElement>, String>>),
}

/// Windows UI Automation provider backed by a dedicated STA (`COINIT_APARTMENTTHREADED`)
/// thread and `IUIAutomationCacheRequest` batching.
pub struct WinUiaProvider {
    tx: mpsc::Sender<UiaCommand>,
}

impl WinUiaProvider {
    /// Spawns the dedicated UIA STA thread and initializes `IUIAutomation`.
    pub fn new() -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<UiaCommand>();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        std::thread::Builder::new()
            .name("zerodrag-uia-sta".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_uia_sta_loop(rx, init_tx);

                #[cfg(not(windows))]
                {
                    let _ = init_tx.send(Ok(()));
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            UiaCommand::SnapshotForeground(reply) => {
                                let _ =
                                    reply
                                        .send(Err("UI Automation is only supported on Windows"
                                            .to_string()));
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn UIA STA thread: {e}"))?;

        init_rx
            .recv()
            .map_err(|_| "UIA STA thread exited during initialization".to_string())??;

        Ok(Self { tx })
    }
}

#[async_trait]
impl UiaProvider for WinUiaProvider {
    async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(UiaCommand::SnapshotForeground(reply_tx))
            .map_err(|_| "UIA STA thread is no longer running".to_string())?;

        let elements = reply_rx
            .await
            .map_err(|_| "UIA STA thread dropped snapshot response".to_string())??;

        Ok(sanitize_ui_elements(elements))
    }
}

#[cfg(windows)]
fn run_uia_sta_loop(rx: mpsc::Receiver<UiaCommand>, init_tx: mpsc::SyncSender<Result<(), String>>) {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, TreeScope_Subtree,
        UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId,
        UIA_IsPasswordPropertyId, UIA_NamePropertyId,
    };

    unsafe {
        let coinit = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if coinit.is_err() {
            let _ = init_tx.send(Err(format!("CoInitializeEx(STA) failed: {coinit:?}")));
            return;
        }

        let automation: IUIAutomation =
            match CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
                Ok(a) => a,
                Err(e) => {
                    let _ =
                        init_tx.send(Err(format!("CoCreateInstance(CUIAutomation) failed: {e}")));
                    CoUninitialize();
                    return;
                }
            };

        let cache_req: IUIAutomationCacheRequest = match automation.CreateCacheRequest() {
            Ok(req) => req,
            Err(e) => {
                let _ = init_tx.send(Err(format!("CreateCacheRequest failed: {e}")));
                CoUninitialize();
                return;
            }
        };

        let setup_res = (|| -> windows::core::Result<()> {
            cache_req.AddProperty(UIA_NamePropertyId)?;
            cache_req.AddProperty(UIA_ControlTypePropertyId)?;
            cache_req.AddProperty(UIA_BoundingRectanglePropertyId)?;
            cache_req.AddProperty(UIA_IsEnabledPropertyId)?;
            cache_req.AddProperty(UIA_IsPasswordPropertyId)?;
            cache_req.SetTreeScope(TreeScope_Subtree)?;
            Ok(())
        })();

        if let Err(e) = setup_res {
            let _ = init_tx.send(Err(format!("IUIAutomationCacheRequest setup failed: {e}")));
            CoUninitialize();
            return;
        }

        let _ = init_tx.send(Ok(()));

        while let Ok(cmd) = rx.recv() {
            match cmd {
                UiaCommand::SnapshotForeground(reply) => {
                    let res = capture_foreground_tree(&automation, &cache_req);
                    let _ = reply.send(res);
                }
            }
        }

        CoUninitialize();
    }
}

#[cfg(windows)]
unsafe fn capture_foreground_tree(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
    cache_req: &windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
) -> Result<Vec<UiElement>, String> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Ok(Vec::new());
    }

    let root = unsafe { automation.ElementFromHandleBuildCache(hwnd, cache_req) }
        .map_err(|e| format!("ElementFromHandleBuildCache failed: {e}"))?;

    let mut out = Vec::new();
    unsafe { collect_cached_subtree(&root, 0, &mut out) };
    Ok(out)
}

#[cfg(windows)]
unsafe fn collect_cached_subtree(
    element: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    depth: usize,
    out: &mut Vec<UiElement>,
) {
    if depth > MAX_UIA_DEPTH || out.len() >= MAX_UIA_ELEMENTS {
        return;
    }

    let is_password = unsafe { element.CachedIsPassword() }
        .map(|b| b.as_bool())
        .unwrap_or(false);

    let name = if is_password {
        "[REDACTED]".to_string()
    } else {
        unsafe { element.CachedName() }
            .map(|b| b.to_string())
            .unwrap_or_default()
    };

    let control_type = unsafe { element.CachedControlType() }
        .map(control_type_name)
        .unwrap_or_else(|_| "Unknown".to_string());

    let bounds = unsafe { element.CachedBoundingRectangle() }
        .map(|r| [r.left, r.top, r.right, r.bottom])
        .unwrap_or([0, 0, 0, 0]);

    let is_enabled = unsafe { element.CachedIsEnabled() }
        .map(|b| b.as_bool())
        .unwrap_or(false);

    out.push(sanitize_ui_element(UiElement {
        name,
        control_type,
        bounds,
        is_enabled,
        is_password,
    }));

    if let Ok(children) = unsafe { element.GetCachedChildren() } {
        let len = unsafe { children.Length() }.unwrap_or(0);
        for i in 0..len {
            if out.len() >= MAX_UIA_ELEMENTS {
                break;
            }
            if let Ok(child) = unsafe { children.GetElement(i) } {
                unsafe { collect_cached_subtree(&child, depth + 1, out) };
            }
        }
    }
}

#[cfg(windows)]
#[allow(non_upper_case_globals)]
fn control_type_name(id: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> String {
    use windows::Win32::UI::Accessibility::*;

    match id {
        UIA_ButtonControlTypeId => "Button",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_CustomControlTypeId => "Custom",
        UIA_DocumentControlTypeId => "Document",
        UIA_EditControlTypeId => "Edit",
        UIA_GroupControlTypeId => "Group",
        UIA_HyperlinkControlTypeId => "Hyperlink",
        UIA_ImageControlTypeId => "Image",
        UIA_ListControlTypeId => "List",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_MenuControlTypeId => "Menu",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_PaneControlTypeId => "Pane",
        UIA_RadioButtonControlTypeId => "RadioButton",
        UIA_ScrollBarControlTypeId => "ScrollBar",
        UIA_SliderControlTypeId => "Slider",
        UIA_TabControlTypeId => "Tab",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_TextControlTypeId => "Text",
        UIA_ToolBarControlTypeId => "ToolBar",
        UIA_TreeControlTypeId => "Tree",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_WindowControlTypeId => "Window",
        _ => return format!("ControlType({})", id.0),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ui_element_redacts_password_name() {
        let elem = UiElement {
            name: "s3cr3t-passw0rd".to_string(),
            control_type: "Edit".to_string(),
            bounds: [10, 20, 210, 50],
            is_enabled: true,
            is_password: true,
        };

        let sanitized = sanitize_ui_element(elem);
        assert!(sanitized.is_password);
        assert_eq!(sanitized.name, "[REDACTED]");
        assert_eq!(sanitized.control_type, "Edit");
        assert_eq!(sanitized.bounds, [10, 20, 210, 50]);
    }

    #[test]
    fn sanitize_ui_elements_preserves_non_password_and_redacts_password() {
        let input = vec![
            UiElement {
                name: "Username".to_string(),
                control_type: "Edit".to_string(),
                bounds: [0, 0, 100, 30],
                is_enabled: true,
                is_password: false,
            },
            UiElement {
                name: "hunter2".to_string(),
                control_type: "Edit".to_string(),
                bounds: [0, 40, 100, 70],
                is_enabled: true,
                is_password: true,
            },
        ];

        let out = sanitize_ui_elements(input);
        assert_eq!(out[0].name, "Username");
        assert_eq!(out[1].name, "[REDACTED]");
    }
}
