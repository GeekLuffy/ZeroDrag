def accessibility(operation, query):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    Atspi.init()
    Atspi.set_timeout(300, 500)
    role, state = Atspi.Role, Atspi.StateType
    controls = {
        role.PUSH_BUTTON: "Button", role.LINK: "Hyperlink", role.TEXT: "Edit",
        role.ENTRY: "Edit", role.PASSWORD_TEXT: "Edit", role.COMBO_BOX: "ComboBox",
        role.CHECK_BOX: "CheckBox", role.RADIO_BUTTON: "RadioButton",
        role.LIST_ITEM: "ListItem", role.MENU_ITEM: "MenuItem",
        role.PAGE_TAB: "TabItem", role.LABEL: "Text", role.TABLE_CELL: "DataItem",
    }
    win = foreground()
    desktop = Atspi.get_desktop(0)

    def children(node):
        count = node.get_child_count()
        if count < 0:
            raise RuntimeError("Incomplete accessibility tree")
        for i in range(count):
            yield node.get_child_at_index(i)

    candidates = [frame for app in children(desktop)
                  if app.get_process_id() == win["pid"]
                  for frame in children(app)
                  if frame.get_state_set().contains(state.ACTIVE)]
    if len(candidates) != 1:
        raise RuntimeError("Cannot determine active AT-SPI frame")
    stack = [candidates[0]]
    result, matches, edit = [], [], None
    visited = 0
    while stack:
        node = stack.pop()
        visited += 1
        if visited > 8192:
            raise RuntimeError("AT-SPI traversal limit reached")
        r = node.get_role()
        states = node.get_state_set()
        if states.contains(state.DEFUNCT) or r == role.INVALID:
            raise RuntimeError("Stale AT-SPI object")
        password = r == role.PASSWORD_TEXT
        # Never inspect password names, attributes, text or descendants.
        if not password:
            stack.extend(children(node))
        if not states.contains(state.SHOWING) or r not in controls:
            continue
        component = node.get_component_iface()
        if not component and not password:
            continue
        rect = component.get_extents(Atspi.CoordType.SCREEN)
        x, y, width, height = rect.x, rect.y, rect.width, rect.height
        l, t, right, bottom = win["bounds"]
        unknown_position = x == 0 and y == 0 and width > 0 and height > 0
        out_of_bounds = (
            width <= 0 or height <= 0
            or x >= right or y >= bottom or x + width <= l or y + height <= t
        )
        # LumiDrag: some headless/Xvfb setups report (0,0) extents because the
        # toolkit cannot resolve the on-screen position. The scan is already
        # scoped to the foreground app's frame subtree, so tolerate unknown
        # position for non-password controls instead of dropping every
        # element. Password fields keep the upstream fail-closed bounds rule.
        if out_of_bounds and not (unknown_position and not password):
            if password:
                raise RuntimeError("Invalid password bounds")
            continue
        name = "[REDACTED]" if password else (node.get_name() or "")[:256]
        enabled = not password and states.contains(state.ENABLED)
        if password or len(result) < 512:
            result.append(dict(name=name, control_type=controls[r], is_enabled=enabled,
                               bounds=[x, y, x + width, y + height], is_password=password))
        if enabled and operation == "invoke" and query and name.casefold() == query.casefold():
            matches.append(node)
        if (enabled and operation == "edit" and controls[r] in ("Edit", "ComboBox")
                and states.contains(state.FOCUSED)):
            text = node.get_text_iface()
            edit = [name, text.get_text(0, 512) if text else None]
    if foreground() != win:
        raise RuntimeError("Foreground changed during AT-SPI scan")
    if operation == "invoke":
        if len(matches) != 1:
            raise RuntimeError("Expected a single matching enabled control")
        action = matches[0].get_action_iface()
        if not action or not action.do_action(0):
            raise RuntimeError("Control cannot be invoked")
        return query
    return edit if operation == "edit" else result

