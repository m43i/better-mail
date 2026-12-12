"""Exercise a real Freedesktop notification and click on a disposable D-Bus session."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

IFACE = "org.freedesktop.Notifications"


def session():
    DBusGMainLoop(set_as_default=True)
    name = dbus.service.BusName(IFACE, bus=dbus.SessionBus())
    observed = []

    class Daemon(dbus.service.Object):
        @dbus.service.method(IFACE, out_signature="as")
        def GetCapabilities(self):
            return ["actions", "body", "body-markup"]

        @dbus.service.method(IFACE, out_signature="ssss")
        def GetServerInformation(self):
            return "Better Mail test", "Better Mail", "1.0", "1.2"

        @dbus.service.signal(IFACE, signature="us")
        def ActionInvoked(self, notification, action):
            pass

        @dbus.service.method(IFACE, in_signature="susssasa{sv}i", out_signature="u")
        def Notify(self, app, replaces, icon, title, body, actions, hints, timeout):
            observed.append((str(title), str(body), list(actions[::2])))
            number = len(observed)
            action = "read" if number == 1 else "snooze"
            GLib.timeout_add(125, lambda: self.ActionInvoked(number, action))
            return number

    daemon = Daemon(name, "/org/freedesktop/Notifications")
    loop = GLib.MainLoop()
    worker = threading.Thread(target=loop.run, daemon=True)
    worker.start()
    try:
        subprocess.run(["cargo", "test", "--locked", "-p", "better-mail-desktop",
                        "freedesktop_notification_action_roundtrip", "--", "--ignored"], check=True,
                       env={**os.environ, "BETTER_MAIL_NOTIFICATION_TEST": "1"})
        assert len(observed) == 2, observed
        title, body, actions = observed[0]
        assert (title, body, set(actions)) == ("Fixture", "One &lt; Two", {"default", "read", "reply"}), observed
        _, body, actions = observed[1]
        assert (body, set(actions)) == ("Pick up prints", {"default", "complete", "snooze"}), observed
    finally:
        loop.quit()
        worker.join(timeout=3)
        daemon.remove_from_connection()


if __name__ == "__main__":
    if len(sys.argv) > 1:
        session()
    else:
        with tempfile.TemporaryDirectory(prefix="better-mail-notifications-") as directory:
            config = Path(directory) / "bus.conf"
            config.write_text('<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>'
                              '<policy context="default"><allow send_destination="*"/><allow own="*"/>'
                              '<allow receive_sender="*"/></policy></busconfig>')
            subprocess.run(["dbus-run-session", "--config-file", config, "--",
                            sys.executable, __file__, "session"], check=True)
