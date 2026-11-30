"""Exercise the shipped X11 binary against an isolated StatusNotifier host."""
import re
import json
import os
import subprocess
import sys
import time
from pathlib import Path

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
from Xlib import X, display, protocol

WATCHER = "org.kde.StatusNotifierWatcher"
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()


class Watcher(dbus.service.Object):
    @dbus.service.method(WATCHER, in_signature="s", out_signature="")
    def RegisterStatusNotifierItem(self, service):
        print("Registered", service, flush=True)

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, prop):
        if prop == "IsStatusNotifierHostRegistered":
            return dbus.Boolean(True)
        raise dbus.exceptions.DBusException("Unknown property")


if "--watcher" in sys.argv:
    watcher = Watcher(dbus.service.BusName(WATCHER, bus), "/StatusNotifierWatcher")
    GLib.MainLoop().run()
    sys.exit()

binary = str(Path("target/release/gewnabber").resolve())


def wait_for(probe):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        value = probe()
        if value:
            return value
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {probe}")


def window_id():
    result = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Gewnabber$"],
                            capture_output=True, text=True)
    return int(result.stdout.splitlines()[0]) if result.stdout else None


app_env = {**os.environ, "XDG_CONFIG_HOME": os.environ["RUNNER_TEMP"]}
with subprocess.Popen([sys.executable, __file__, "--watcher"]) as watcher:
    try:
        wait_for(lambda: bus.name_has_owner(WATCHER))
        trace_path = Path(os.environ["RUNNER_TEMP"]) / "tray-wayland-trace.log"
        if "--native-close" in sys.argv:
            app_env["WAYLAND_DEBUG"] = "client"
        with trace_path.open("w") as trace, subprocess.Popen(
                [binary], env=app_env, stderr=trace if "--native-close" in sys.argv else None) as app:
            try:
                name = wait_for(lambda: next((n for n in bus.list_names()
                                    if n.startswith(f"org.kde.StatusNotifierItem-{app.pid}-")), None))
                obj = bus.get_object(name, "/StatusNotifierItem")
                assert obj.Get("org.kde.StatusNotifierItem", "IconPixmap",
                               dbus_interface="org.freedesktop.DBus.Properties")
                menu = dbus.Interface(bus.get_object(name, "/MenuBar"), "com.canonical.dbusmenu")
                _, layout = menu.GetLayout(0, -1, ["label"])
                entries = {props.get("label"): item for item, props, _ in layout[2]}
                def click(label):
                    menu.Event(entries[label], "clicked", dbus.String("", variant_level=1), dbus.UInt32(0))

                if "--native-close" in sys.argv:
                    def native_window():
                        tree = json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"]))
                        pending = [tree]
                        while pending:
                            node = pending.pop()
                            if node.get("app_id") == "gewnabber" and node.get("pid") == app.pid:
                                return node["id"]
                            pending.extend(node.get("nodes", []) + node.get("floating_nodes", []))

                    def close_native():
                        window = wait_for(native_window)
                        subprocess.run(["swaymsg", f"[con_id={window}]", "kill"], check=True)
                        wait_for(lambda: not native_window())
                        # An unmapped role can still show up as an unknown app in the dock.
                        def roles_released():
                            log = trace_path.read_text(errors="replace")
                            created = re.findall(r"get_toplevel\(new id xdg_toplevel[@#](\d+)", log)
                            destroyed = re.findall(r"xdg_toplevel[@#](\d+)\.destroy\(", log)
                            return bool(created) and sorted(created) == sorted(destroyed)
                        wait_for(roles_released)
                        assert app.poll() is None

                    close_native()
                    click("Open Gewnabber")
                    close_native()
                    obj.Activate(0, 0, dbus_interface="org.kde.StatusNotifierItem")
                    close_native()
                    subprocess.run([binary], env=app_env, check=True, timeout=5)
                    close_native()
                elif "--wayland" in sys.argv:
                    # Exercise the native surface activation path without an X server.
                    click("Open Gewnabber")
                    subprocess.run([binary], env=app_env, check=True, timeout=5)
                    assert app.poll() is None
                else:
                    xid = wait_for(window_id)
                    xserver = display.Display()
                    window = xserver.create_resource_object("window", xid)

                    def close_window():
                        event = protocol.event.ClientMessage(window=window,
                            client_type=xserver.intern_atom("WM_PROTOCOLS"),
                            data=(32, [xserver.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]))
                        window.send_event(event)
                        xserver.flush()
                        wait_for(lambda: window.get_attributes().map_state != X.IsViewable)
                        assert app.poll() is None

                    close_window()
                    click("Open Gewnabber")
                    assert wait_for(window_id) == xid
                    close_window()
                    obj.Activate(0, 0, dbus_interface="org.kde.StatusNotifierItem")
                    assert wait_for(window_id) == xid
                    close_window()
                    subprocess.run([binary], env=app_env, check=True, timeout=5)
                    assert wait_for(window_id) == xid
                    close_window()
                click("Quit Gewnabber")
                assert app.wait(timeout=10) == 0
            finally:
                if app.poll() is None:
                    app.terminate()
    finally:
        watcher.terminate()
