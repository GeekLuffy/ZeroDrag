"""Embedded Linux desktop bridge. Called by absolute path python3 -I -c."""
import json
import os
import subprocess
import sys
import time


def command(*args):
    return subprocess.check_output(args, timeout=1.5, stderr=subprocess.DEVNULL)


def kind():
    if os.getenv("HYPRLAND_INSTANCE_SIGNATURE"):
        return "hypr"
    if os.getenv("SWAYSOCK"):
        return "sway"
    if os.getenv("WAYLAND_DISPLAY") or os.getenv("XDG_SESSION_TYPE") == "wayland":
        raise RuntimeError("This Wayland compositor cannot report foreground windows")
    return "x11"


def window(handle, title, app, pid, box, active):
    x, y, width, height = box
    if not handle or width <= 0 or height <= 0:
        return None
    try:
        process = os.path.basename(os.readlink(f"/proc/{int(pid)}/exe"))
    except (ValueError, TypeError, OSError):
        process = app or ""
    return dict(hwnd=handle, title=title or "", process_name=process,
                bounds=[x, y, x + width, y + height], is_foreground=active,
                pid=pid)


def x11_windows():
    from Xlib import X, display
    server = display.Display()
    root = server.screen().root

    def prop(win, name):
        value = win.get_full_property(server.intern_atom(name), X.AnyPropertyType)
        return value.value if value else []

    active = prop(root, "_NET_ACTIVE_WINDOW")
    clients = prop(root, "_NET_CLIENT_LIST_STACKING")
    if not len(clients):
        clients = prop(root, "_NET_CLIENT_LIST")
    for handle in clients:
        win = server.create_resource_object("window", handle)
        if win.get_attributes().map_state != X.IsViewable:
            continue
        geometry = win.get_geometry()
        # Translate the client origin through any reparenting WM frame.
        pos = root.translate_coords(win, 0, 0)
        title = bytes(prop(win, "_NET_WM_NAME")).decode("utf-8", "replace")
        cls = win.get_wm_class() or ("", "")
        pid = prop(win, "_NET_WM_PID")
        # Include server-side decorations: excluded-app title bars may be sensitive.
        extents = prop(win, "_NET_FRAME_EXTENTS")
        left, right, top, bottom = extents if len(extents) else (0, 0, 0, 0)
        info = window(handle, title or win.get_wm_name(), cls[-1],
                      pid[0] if len(pid) else None,
                      [pos.x - left, pos.y - top, geometry.width + left + right,
                       geometry.height + top + bottom],
                      bool(len(active) and handle == active[0]))
        if info is not None:
            yield info
    server.close()


def sway_windows(node):
    if node.get("pid") and node.get("type") in ("con", "floating_con"):
        box = node["rect"]
        app = node.get("app_id") or node.get("window_properties", {}).get("class")
        info = window(node["id"], node.get("name"), app, node["pid"],
                      [box[k] for k in ("x", "y", "width", "height")], node["focused"])
        if info is not None:
            yield info
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        yield from sway_windows(child)


def windows():
    backend = kind()
    if backend == "x11":
        return list(x11_windows())
    if backend == "sway":
        return list(sway_windows(json.loads(command("swaymsg", "-r", "-t", "get_tree"))))
    active = json.loads(command("hyprctl", "-j", "activewindow")).get("address")
    result = []
    for w in json.loads(command("hyprctl", "-j", "clients")):
        if not w.get("mapped", True):
            continue
        info = window(int(w["address"], 16), w["title"], w["class"], w.get("pid"),
                      w["at"] + w["size"], w["address"] == active)
        if info is not None:
            result.append(info)
    return result


def foreground():
    return next(w for w in windows() if w["is_foreground"])


def focus(handle):
    backend = kind()
    if backend == "x11":
        command("xdotool", "windowactivate", str(handle))
    elif backend == "sway":
        command("swaymsg", f"[con_id={handle}]", "focus")
    else:
        command("hyprctl", "dispatch", "focuswindow", f"address:{hex(handle)}")
    for _ in range(10):
        for w in windows():
            if w["is_foreground"] and w["hwnd"] == handle:
                return w
        time.sleep(0.035)
    raise RuntimeError("Window did not receive focus")

