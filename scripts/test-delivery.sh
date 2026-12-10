#!/usr/bin/env bash
# Real mail delivery and keyring persistence in an isolated Linux desktop session.
set -euo pipefail
fixture=$(mktemp -d)
server_pid=
cleanup() {
  if [[ -n "$server_pid" ]]; then kill "$server_pid" 2>/dev/null || true; wait "$server_pid" 2>/dev/null || true; fi
  rm -rf -- "$fixture"
}
trap cleanup EXIT
mkdir -m 700 "$fixture"/{data,config,runtime}
version=2.1.17
curl -fsSL "https://repo.maven.apache.org/maven2/com/icegreen/greenmail-standalone/$version/greenmail-standalone-$version.jar" -o "$fixture/server.jar"
echo "305c86a4c0d116e601a65f4316f38065b398e82b84bca1c67216b012bdc72195  $fixture/server.jar" | sha256sum --check --status
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost \
  -addext 'subjectAltName=DNS:localhost,IP:127.0.0.1' -keyout "$fixture/key" -out "$fixture/ca.pem" 2>"$fixture/openssl.log"
openssl pkcs12 -export -out "$fixture/tls.p12" -inkey "$fixture/key" -in "$fixture/ca.pem" -passout pass:test-only
read -r imaps smtps imap_starttls smtp_starttls < <(python3 - <<'PY'
import socket
with socket.socket() as a, socket.socket() as b, socket.socket() as c, socket.socket() as d:
    sockets = (a, b, c, d)
    for s in sockets:
        s.bind(("127.0.0.1", 0))
    print(*(s.getsockname()[1] for s in sockets))
PY
)
java -Dgreenmail.setup.starttlsenabled=true \
  -Dgreenmail.smtp.hostname=127.0.0.1 -Dgreenmail.smtp.port="$smtp_starttls" \
  -Dgreenmail.imap.hostname=127.0.0.1 -Dgreenmail.imap.port="$imap_starttls" \
  -Dgreenmail.smtps.hostname=127.0.0.1 -Dgreenmail.smtps.port="$smtps" \
  -Dgreenmail.imaps.hostname=127.0.0.1 -Dgreenmail.imaps.port="$imaps" \
  -Dgreenmail.users='sender:example@localhost,reader:example@localhost' \
  -Dgreenmail.tls.keystore.file="$fixture/tls.p12" -Dgreenmail.tls.keystore.password=test-only \
  -Djavax.net.ssl.keyStore="$fixture/tls.p12" -Djavax.net.ssl.keyStorePassword=test-only \
  -jar "$fixture/server.jar" >"$fixture/server.log" 2>&1 &
server_pid=$!
python3 - "$imaps" "$fixture/ca.pem" <<'PY'
import datetime, imaplib, ssl, sys, time
context = ssl.create_default_context(cafile=sys.argv[2])
for user in ["sender", "reader"]:
    for attempt in range(50):
        try:
            client = imaplib.IMAP4_SSL("localhost", int(sys.argv[1]), ssl_context=context, timeout=5)
            break
        except ConnectionRefusedError:
            if attempt == 49:
                raise
            time.sleep(.2)
    with client:
        client.login(user, "example")
        for folder in ("Sent", "Deleted Messages", "Archive", "Drafts", "Writing"):
            assert client.create(f'"{folder}"')[0] == "OK"
        if user == "reader":
            for day in reversed(range(42)):
                date = datetime.datetime(2025, 1, 1, tzinfo=datetime.timezone.utc) + datetime.timedelta(days=day)
                message = f"From: sender@localhost\r\nSubject: Imported {day}\r\n\r\nArchive\r\n".encode()
                assert client.append("Archive", None, date, message)[0] == "OK"
PY
export BETTER_MAIL_TEST_IMAP_STARTTLS="$imap_starttls" BETTER_MAIL_TEST_SMTP_STARTTLS="$smtp_starttls"
export SSL_CERT_FILE="$fixture/ca.pem" BETTER_MAIL_TEST_IMAPS="$imaps" BETTER_MAIL_TEST_SMTPS="$smtps"
export XDG_DATA_HOME="$fixture/data" XDG_CONFIG_HOME="$fixture/config" XDG_RUNTIME_DIR="$fixture/runtime"
dbus-run-session -- bash -ec '
  printf fixture | gnome-keyring-daemon --unlock --components=secrets > /dev/null
  cargo test --locked -p mail-engine --test delivery -- --ignored
'
