#!/usr/bin/env bash
# Signs one macOS target's CLI binaries with the Developer ID certificate
# (hardened runtime, a fixed identifier per binary) and notarizes them, in
# place, before package-cli.sh packs them.
#
#   scripts/release/sign-macos.sh <bin-dir> <bin>...
#
# Why: an ad-hoc signature is the build's hash, so every release is a new
# program to macOS and loses its firewall rule and Keychain access. A
# Developer ID signature's designated requirement is "identifier
# dev.beagletools.<bin>, signed by this team", the same for every release.
#
# Reads (from Actions secrets; never echoed):
#   MACOS_CERT_P12           base64 .p12 of the Developer ID Application cert + key
#   MACOS_CERT_PASSWORD      the .p12's password
#   MACOS_KEYCHAIN_PASSWORD  any string: locks the throwaway keychain
#   NOTARY_KEY_P8            base64 App Store Connect API key (.p8)
#   NOTARY_KEY_ID, NOTARY_ISSUER_ID
#   SIGNING_KEYCHAIN         where to make the throwaway keychain (the
#                            workflow deletes it in an always() step)
#
# Without the certificate (a fork, a repo with no secrets yet) it warns and
# exits 0: the release ships ad-hoc signed, as before. Without the notary
# key it signs and warns that notarization was skipped.
set -euo pipefail

bin_dir=${1:?usage: sign-macos.sh <bin-dir> <bin>...}
shift
[ "$#" -gt 0 ] || { echo "no binaries named" >&2; exit 1; }

if [ -z "${MACOS_CERT_P12:-}" ] || [ -z "${MACOS_CERT_PASSWORD:-}" ] ||
  [ -z "${MACOS_KEYCHAIN_PASSWORD:-}" ]; then
  echo "::warning::MACOS_CERT_* secrets not set: shipping ad-hoc signed binaries (macOS asks again for firewall and Keychain access after each update)"
  exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
keychain=${SIGNING_KEYCHAIN:-$work/signing.keychain-db}

# A throwaway keychain holding only the certificate, unlocked for this job.
security create-keychain -p "$MACOS_KEYCHAIN_PASSWORD" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$MACOS_KEYCHAIN_PASSWORD" "$keychain"
printf '%s' "$MACOS_CERT_P12" | base64 --decode >"$work/cert.p12"
security import "$work/cert.p12" -k "$keychain" -P "$MACOS_CERT_PASSWORD" \
  -T /usr/bin/codesign >/dev/null
rm -f "$work/cert.p12"
# Lets codesign use the key without a dialog.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s \
  -k "$MACOS_KEYCHAIN_PASSWORD" "$keychain" >/dev/null
# codesign --timestamp looks the chain up through the search list.
# shellcheck disable=SC2046 # the existing list is whitespace-separated paths
security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')

identity=$(security find-identity -v -p codesigning "$keychain" |
  awk '/Developer ID Application/ { print $2; exit }')
[ -n "$identity" ] || {
  echo "::error::no Developer ID Application identity in MACOS_CERT_P12"
  exit 1
}

for bin in "$@"; do
  path="$bin_dir/$bin"
  [ -x "$path" ] || { echo "missing binary $path" >&2; exit 1; }
  # The identifier must never change: it is half of the requirement the
  # firewall and Keychain remember.
  codesign --force --options runtime --timestamp \
    --identifier "dev.beagletools.$bin" \
    --keychain "$keychain" --sign "$identity" "$path"
  codesign --verify --strict --verbose=2 "$path"
done

if [ -z "${NOTARY_KEY_P8:-}" ] || [ -z "${NOTARY_KEY_ID:-}" ] ||
  [ -z "${NOTARY_ISSUER_ID:-}" ]; then
  echo "::warning::NOTARY_* secrets not set: signed but not notarized"
  exit 0
fi

# A bare executable can't be stapled; Apple records the notarization and
# Gatekeeper looks it up online.
printf '%s' "$NOTARY_KEY_P8" | base64 --decode >"$work/key.p8"
(cd "$bin_dir" && zip -q "$work/notarize.zip" "$@")
result=$(xcrun notarytool submit "$work/notarize.zip" \
  --key "$work/key.p8" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER_ID" \
  --wait --timeout 30m --output-format json)
field() { node -e 'const j = JSON.parse(require("fs").readFileSync(0, "utf8")); console.log(j[process.argv[1]] ?? "")' "$1"; }
status=$(printf '%s' "$result" | field status)
id=$(printf '%s' "$result" | field id)
echo "notarytool: $status ($id)"
if [ "$status" != "Accepted" ]; then
  xcrun notarytool log "$id" --key "$work/key.p8" --key-id "$NOTARY_KEY_ID" \
    --issuer "$NOTARY_ISSUER_ID" || true
  echo "::error::notarization $status"
  exit 1
fi
