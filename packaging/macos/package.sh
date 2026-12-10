#!/usr/bin/env bash
set -euo pipefail
app="target/release/Better Mail.app"
dmg="dist/out/better-mail-macos-arm64.dmg"
mkdir -p dist/dmg dist/out
identity=-
notarizing=false
if [ -n "${MACOS_CERTIFICATE:-}" ]; then
  # A keychain of its own for the certificate, gone when the script ends.
  keychain="$PWD/dist/signing.keychain-db"
  keychain_password=$(uuidgen)
  searched=$(security list-keychains -d user | tr -d '"')
  security create-keychain -p "$keychain_password" "$keychain"
  # shellcheck disable=SC2086 # One keychain path per line, none with spaces.
  trap 'security list-keychains -d user -s $searched; security delete-keychain "$keychain"; rm -f dist/api-key.p8 dist/certificate.p12' EXIT
  security set-keychain-settings -lut 3600 "$keychain"
  security unlock-keychain -p "$keychain_password" "$keychain"
  printf '%s' "$MACOS_CERTIFICATE" | base64 --decode > dist/certificate.p12
  security import dist/certificate.p12 -k "$keychain" -P "${MACOS_CERTIFICATE_PASSWORD:-}" -T /usr/bin/codesign
  rm dist/certificate.p12
  # codesign may use the key without asking, and finds the certificate's chain in the search list.
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null
  # shellcheck disable=SC2086
  security list-keychains -d user -s "$keychain" $searched
  identity=$(security find-identity -p codesigning "$keychain" | awk '$1 == "1)" { print $2; exit }')
  if [ -z "$identity" ]; then
    echo "MACOS_CERTIFICATE holds no code signing identity" >&2
    exit 1
  fi
  if [ -n "${APPLE_API_KEY:-}" ]; then
    printf '%s' "$APPLE_API_KEY" | base64 --decode > dist/api-key.p8
    notarizing=true
  else
    echo "::warning::No APPLE_API_KEY: the app is signed but not notarized, so macOS still warns."
  fi
fi

# Reads one field of notarytool's JSON answer.
field() { python3 -c 'import json, sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }

# Notarizes a .zip or .dmg, failing with Apple's log unless it is accepted.
notarize() {
  local result id
  result=$(xcrun notarytool submit "$1" --key dist/api-key.p8 --key-id "$APPLE_API_KEY_ID" \
    --issuer "$APPLE_API_ISSUER_ID" --wait --output-format json)
  if [ "$(field status <<<"$result")" != Accepted ]; then
    id=$(field id <<<"$result")
    xcrun notarytool log "$id" --key dist/api-key.p8 --key-id "$APPLE_API_KEY_ID" \
      --issuer "$APPLE_API_ISSUER_ID" >&2
    echo "Notarizing $1 failed: $result" >&2
    return 1
  fi
}

if [ "$identity" = - ]; then
  codesign --force --deep --sign - "$app"
else
  codesign --force --options runtime --timestamp \
    --sign "$identity" "$app"
fi
if $notarizing; then
  ditto -c -k --keepParent "$app" dist/notarize.zip
  notarize dist/notarize.zip
  rm dist/notarize.zip
  xcrun stapler staple "$app"
fi
ditto -c -k --sequesterRsrc --keepParent "$app" dist/out/better-mail-macos-arm64.zip
ditto "$app" "dist/dmg/Better Mail.app"
ln -sf /Applications dist/dmg/Applications
hdiutil create -quiet -ov -volname 'Better Mail' -srcfolder dist/dmg -format UDZO "$dmg"
if [ "$identity" != - ]; then
  codesign --timestamp --sign "$identity" "$dmg"
fi
if $notarizing; then
  notarize "$dmg"
  xcrun stapler staple "$dmg"
fi
