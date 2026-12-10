"""Exercise the native Linux tray on a private session bus and headless Wayland display."""
import json
import os
from pathlib import Path
import subprocess
import sqlite3
import uuid
import sys
import tempfile
import time

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

APP_ID = "com.bettermail.Desktop"
WATCHER = "org.kde.StatusNotifierWatcher"
SCRIPT = Path(__file__).resolve()
BINARY = Path(os.environ.get("BETTER_MAIL_TEST_BINARY", SCRIPT.parents[1] / "target/debug/better-mail")).resolve()


def serve_watcher(directory):
    DBusGMainLoop(set_as_default=True)
    name = dbus.service.BusName(WATCHER, bus=dbus.SessionBus())

    def record_badge(uri, props):
        if uri == f"application://{APP_ID}.desktop" and props.get("count-visible"):
            (directory / "badge").write_text(str(int(props["count"])))

    dbus.SessionBus().add_signal_receiver(record_badge, signal_name="Update",
                                         dbus_interface="com.canonical.Unity.LauncherEntry")

    class Watcher(dbus.service.Object):
        @dbus.service.method(WATCHER, in_signature="s", out_signature="")
        def RegisterStatusNotifierItem(self, item):
            (directory / "item").write_text(str(item))

        @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
        def Get(self, interface, prop):
            if interface == WATCHER and prop == "IsStatusNotifierHostRegistered":
                return dbus.Boolean(True)
            raise dbus.exceptions.DBusException("org.freedesktop.DBus.Error.UnknownProperty")

    watcher = Watcher(name, "/StatusNotifierWatcher")
    (directory / "ready").touch()
    try:
        GLib.MainLoop().run()
    finally:
        watcher.remove_from_connection()


def wait_for(predicate, description):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if result := predicate():
            return result
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {description}")


def has_window():
    def matches(node):
        return node.get("app_id") == APP_ID or any(
            matches(child) for child in node["nodes"] + node["floating_nodes"]
        )

    tree = subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"])
    return matches(json.loads(tree))


def seed_offline_unread():
    # The private test bus has no keyring. The fixture has no credentials, and its only
    # configured endpoint is loopback. Startup must recover its badge entirely from SQLite.
    profile = {"id": str(uuid.uuid4()), "email": "fixture@example.org", "provider":
               {"ExchangeServer": {"endpoint": "https://127.0.0.1:9", "username": "fixture"}}}
    folder = {"id": "test-inbox", "name": "Inbox", "inbox": True}
    msg = {"id": "1", "subject": "Offline", "from": "a@example.org", "date": "", "read": False, "starred": False}
    thread = str(uuid.uuid4())
    db_path = Path(os.environ["XDG_DATA_HOME"]) / "better-mail" / "mail.sqlite3"
    with sqlite3.connect(db_path) as db:
        db.execute("INSERT INTO accounts VALUES (?,?,?)", (profile["id"], profile["email"], json.dumps(profile)))
        db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES (?,'folders','','',?)",
                   (profile["id"], json.dumps([folder]).encode()))
        db.execute("INSERT INTO threads(id) VALUES (?)", (thread,))
        db.execute("INSERT INTO thread_messages VALUES (?,?,?,?,?)",
                   (profile["id"], folder["id"], msg["id"], thread, json.dumps(msg).encode()))


def run_session(directory):
    children = []

    def start(args):
        child = subprocess.Popen(args, stdout=subprocess.DEVNULL)
        children.append(child)
        return child

    def close_window():
        subprocess.run(["swaymsg", f'[app_id="{APP_ID}"] kill'], check=True, stdout=subprocess.DEVNULL)
        wait_for(lambda: not has_window(), "the window to close")

    def start_watcher():
        for path in ["item", "ready"]:
            (directory / path).unlink(missing_ok=True)
        watcher = start([sys.executable, SCRIPT, "watcher", directory])
        wait_for(lambda: (directory / "ready").exists(), "the tray host")
        return watcher

    def launch(*args):
        app = start([BINARY, *args])
        wait_for(has_window, "the mail window")
        return app

    try:
        config = directory / "sway.conf"
        config.write_text("output * resolution 1280x800\n")
        start(["sway", "--unsupported-gpu", "-c", config])
        runtime = Path(os.environ["XDG_RUNTIME_DIR"])
        display = wait_for(lambda: next(runtime.glob("wayland-[0-9]"), None), "Wayland")
        os.environ["WAYLAND_DISPLAY"] = display.name
        os.environ["SWAYSOCK"] = str(wait_for(lambda: next(runtime.glob("sway-ipc.*.sock"), None), "Sway IPC"))
        watcher = start_watcher()
        app = launch()
        wait_for(lambda: (directory / "item").is_file(), "tray registration")
        bus = dbus.SessionBus()
        item = bus.get_object((directory / "item").read_text(), "/StatusNotifierItem")
        def pixmap(item):
            images = item.Get("org.kde.StatusNotifierItem", "IconPixmap", dbus_interface=dbus.PROPERTIES_IFACE)
            return bytes(images[0][2])

        plain_icon = pixmap(item)
        close_window()
        item.Activate(0, 0, dbus_interface="org.kde.StatusNotifierItem")
        wait_for(has_window, "tray activation")
        close_window()
        subprocess.run([BINARY], timeout=10, check=True)
        wait_for(has_window, "activation from a second launch")
        close_window()
        watcher.terminate()
        watcher.wait(timeout=5)
        wait_for(has_window, "recovery after losing the tray host")
        close_window()
        assert app.wait(timeout=10) == 0

        seed_offline_unread()
        start_watcher()

        def saved_link(subject):
            db_path = Path(os.environ["XDG_DATA_HOME"]) / "better-mail" / "mail.sqlite3"
            with sqlite3.connect(db_path) as db:
                rows = db.execute("SELECT draft FROM drafts WHERE subject = ?", (subject,)).fetchall()
            assert len(rows) <= 1, "one draft per link activation"
            return json.loads(rows[0][0]) if rows else None

        def verify_link(subject):
            draft = wait_for(lambda: saved_link(subject), f"the {subject} draft")
            assert draft["to"] == "team+list@example.org"
            assert draft["cc"] == "copy@example.org"
            assert draft["bcc"] == "private@example.org"
            assert draft["body"] == "First line\nSecond + line"

        def link(subject):
            return ("mailto:team+list@example.org?cc=copy@example.org&bcc=private@example.org"
                    f"&subject={subject}&body=First%20line%0D%0ASecond%20%2B%20line")

        app = launch(link("Cold"))
        verify_link("Cold")
        wait_for(lambda: (directory / "item").is_file(), "tray registration")
        dest = (directory / "item").read_text()
        item = bus.get_object(dest, "/StatusNotifierItem")
        wait_for(lambda: "1 unread message" in str(item.Get("org.kde.StatusNotifierItem", "ToolTip",
                                                    dbus_interface=dbus.PROPERTIES_IFACE)), "saved unread count")
        wait_for(lambda: pixmap(item) != plain_icon, "the unread icon to reach the tray host")
        wait_for(lambda: (directory / "badge").is_file() and (directory / "badge").read_text() == "1",
                 "the launcher badge on the application's desktop entry")
        path = item.Get("org.kde.StatusNotifierItem", "Menu", dbus_interface=dbus.PROPERTIES_IFACE)
        menu = dbus.Interface(bus.get_object(dest, path), "com.canonical.dbusmenu")
        _, root = menu.GetLayout(0, -1, dbus.Array([], signature="s"))
        actions = {entry[1].get("label"): entry[0] for entry in root[2]}
        assert "Open Better Mail" in actions
        close_window()
        # Exercise the shipped desktop entry and actual MIME dispatcher on the private display.
        apps = Path(os.environ["XDG_DATA_HOME"]) / "applications"
        apps.mkdir(exist_ok=True, parents=True)
        entry = f"{APP_ID}.desktop"
        (apps / entry).write_bytes((SCRIPT.parents[1] / "apps/desktop/linux" / entry).read_bytes())
        bin_dir = directory / "bin"
        bin_dir.mkdir()
        (bin_dir / "better-mail").symlink_to(BINARY)
        os.environ["PATH"] = str(bin_dir) + os.pathsep + os.environ["PATH"]
        subprocess.run(["xdg-mime", "default", entry, "x-scheme-handler/mailto"], check=True)
        subprocess.run(["gio", "open", link("Forwarded")], check=True, timeout=10)
        wait_for(has_window, "the mailto link to reopen the tray window")
        assert app.poll() is None, "link should reopen the running instance"
        verify_link("Forwarded")
        verify_link("Cold")
        close_window()
        for label in ["Check for new mail", "Quit Better Mail"]:
            menu.Event(actions[label], "clicked", dbus.String(""), dbus.UInt32(0))
        assert app.wait(timeout=10) == 0

        config = Path(os.environ["XDG_CONFIG_HOME"]) / "better-mail"
        config.mkdir(exist_ok=True, parents=True)
        (config / "appearance.json").write_text('{"close_to_tray": false}')
        app = launch()
        close_window()
        assert app.wait(timeout=10) == 0
    except Exception:
        print("Test processes:", [(str(p.args[0]), p.pid, p.poll()) for p in children], file=sys.stderr)
        raise
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()


def main():
    if len(sys.argv) > 1:
        {"session": run_session, "watcher": serve_watcher}[sys.argv[1]](Path(sys.argv[2]))
        return
    with tempfile.TemporaryDirectory(prefix="better-mail-tray-") as tmp:
        directory = Path(tmp)
        env = os.environ.copy()
        for key in ["DISPLAY", "WAYLAND_DISPLAY", "SWAYSOCK", "I3SOCK", "DBUS_SESSION_BUS_ADDRESS"]:
            env.pop(key, None)
        for key in ["RUNTIME_DIR", "CONFIG_HOME", "DATA_HOME", "CACHE_HOME", "STATE_HOME"]:
            path = directory / key.lower()
            path.mkdir(mode=0o700)
            env["XDG_" + key] = str(path)
        env["HOME"] = str(directory)
        env.update(WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_LIBINPUT_NO_DEVICES="1",
                   XDG_CURRENT_DESKTOP="sway", XDG_SESSION_TYPE="wayland", LC_ALL="C", LANG="C")
        # No service activation from the real desktop (including portals or a keyring).
        config = directory / "bus.conf"
        config.write_text('<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>'
                          '<policy context="default"><allow send_destination="*"/><allow own="*"/>'
                          '<allow receive_sender="*"/></policy></busconfig>')
        subprocess.run(["dbus-run-session", "--config-file", config, "--",
                        sys.executable, SCRIPT, "session", directory], env=env, check=True)
        print("Native Linux tray lifecycle passed.")


if __name__ == "__main__":
    main()
