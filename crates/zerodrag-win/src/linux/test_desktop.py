"""Headless tests for the exact helper fragments embedded by uia.rs."""
import io
import json
import os
import struct
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).parent
HELPER = "\n".join((HERE / name).read_text(encoding="utf-8")
                   for name in ("desktop.py", "atspi.py", "frame.py"))


class DesktopTests(unittest.TestCase):
    def setUp(self):
        self.bridge = {"__name__": "embedded"}
        exec(HELPER, self.bridge)
        tree = {"nodes": [{"type": "con", "id": 9, "pid": 42, "focused": True,
                           "name": "Test window", "app_id": "Test",
                           "rect": dict(x=16, y=16, width=96, height=96)}]}
        (self.win,) = self.bridge["sway_windows"](tree)
        self.bridge["foreground"] = lambda: self.win

    def password_snapshot(self, x=32):
        roles = "PUSH_BUTTON LINK TEXT ENTRY PASSWORD_TEXT COMBO_BOX CHECK_BOX RADIO_BUTTON LIST_ITEM MENU_ITEM PAGE_TAB LABEL TABLE_CELL INVALID FRAME"
        role = SimpleNamespace(**{name: name for name in roles.split()})
        state = SimpleNamespace(ACTIVE=1, SHOWING=2, ENABLED=3, DEFUNCT=4)

        def node(kind, children=()):
            return SimpleNamespace(get_role=lambda: kind,
                                   get_state_set=lambda: SimpleNamespace(contains=lambda k: k != state.DEFUNCT),
                                   get_child_count=lambda: len(children), get_child_at_index=children.__getitem__)

        # No get_name/get_text methods. Accessing either fails the test.
        password = node(role.PASSWORD_TEXT)
        rect = SimpleNamespace(x=x, y=32, width=32, height=32)
        password.get_component_iface = lambda: SimpleNamespace(get_extents=lambda coord: rect)
        app = node(None, [node(role.FRAME, [password])])
        app.get_process_id = lambda: 42
        api = SimpleNamespace(Role=role, StateType=state, CoordType=SimpleNamespace(SCREEN=1),
                              init=lambda: None, set_timeout=lambda *args: None,
                              get_desktop=lambda index: node(None, [app]))
        modules = {"gi": SimpleNamespace(require_version=lambda *args: None),
                   "gi.repository": SimpleNamespace(Atspi=api)}
        with patch.dict(sys.modules, modules):
            return self.bridge["accessibility"]("snapshot", "")

    def test_atspi_password_role(self):
        self.assertEqual(self.win["bounds"], [16, 16, 112, 112])
        (element,) = self.password_snapshot()
        self.assertTrue(element["is_password"])
        self.assertFalse(element["is_enabled"])
        self.assertEqual(element["name"], "[REDACTED]")
        self.assertEqual(element["bounds"], [32, 32, 64, 64])
        with self.assertRaises(RuntimeError):
            self.password_snapshot(x=-1000)

    @unittest.skipUnless(os.getenv("ZERODRAG_TEST_XVFB") == "1", "isolated Xvfb only")
    def test_x11_pixels_and_window_geometry(self):
        from Xlib import X, Xatom, display
        from PIL import Image
        server = display.Display()
        self.addCleanup(server.close)
        screen = server.screen()
        root = screen.root
        client = root.create_window(32, 32, 128, 128, 0, screen.root_depth,
                                    X.InputOutput, X.CopyFromParent,
                                    background_pixel=screen.white_pixel)
        client.set_wm_name("Test window")
        client.set_wm_class("test", "Test")
        client.map()
        for name in ("_NET_CLIENT_LIST_STACKING", "_NET_ACTIVE_WINDOW"):
            root.change_property(server.intern_atom(name), Xatom.WINDOW, 32, [client.id])
        server.sync()
        (item,) = self.bridge["windows"]()
        self.assertEqual(item["bounds"], [32, 32, 160, 160])
        self.assertTrue(item["is_foreground"])
        output = io.BytesIO()
        with patch.object(sys, "stdout", SimpleNamespace(buffer=output)):
            self.bridge["frame"](dict(passwords=[[48, 48, 80, 80]],
                                      excluded=[[96, 96, 128, 128]],
                                      private=False, watch=None))
        image = Image.open(io.BytesIO(output.getvalue()[264:])).convert("L")
        self.assertGreater(image.getpixel((144, 144)), 250)
        self.assertLess(image.getpixel((64, 64)), 5)
        self.assertLess(image.getpixel((112, 112)), 5)

    def test_redaction_before_jpeg(self):
        from PIL import Image
        self.bridge["kind"] = lambda: "sway"
        (secret,) = self.password_snapshot()
        request = dict(passwords=[secret["bounds"]], excluded=[[80, 80, 144, 144]],
                       private=True, watch=secret["bounds"])
        source = io.BytesIO()
        Image.new("RGB", (128, 128), "white").save(source, format="PPM")

        def command(*args):
            if args[0] == "swaymsg":
                return json.dumps([dict(active=True, rect=dict(x=0, y=0))])
            self.assertEqual(args, ("grim", "-s", "1", "-t", "ppm", "-"))
            return source.getvalue()

        self.bridge["command"] = command
        output = io.BytesIO()
        with patch.object(sys, "stdout", SimpleNamespace(buffer=output)):
            self.bridge["frame"](request)
        data = output.getvalue()
        self.assertEqual(struct.unpack("<II", data[:8]), (128, 128))
        self.assertEqual(data[8:264], bytes(256))  # Password ROI also masked.
        image = Image.open(io.BytesIO(data[264:])).convert("L")
        for point in [(48, 48), (96, 96), (8, 8)]:
            self.assertLess(image.getpixel(point), 5)
        self.assertGreater(image.getpixel((24, 24)), 250)


if __name__ == "__main__":
    unittest.main()

