---
title: Secrets and Signing
tags: [devops, security, signing, secrets]
created: 2026-12-17
updated: 2026-12-17
---

# Secrets and Signing

The pipeline needs a few secrets to sign what it ships and to write to the
Homebrew tap. This note lists each one **by name and purpose only** and
explains the signing state of each kind of artifact. Hub: [[DevOps]].
Home: [[Home]]. Security as a whole is in [[Security Model]].

Secrets are GitHub Actions repository secrets. Values never appear in the
repo, in logs, or in these docs.

## The secrets

| Secret | Used by | Purpose | If missing |
| --- | --- | --- | --- |
| `GITHUB_TOKEN` | every workflow | Built in. Tags, releases, uploads, GHCR push. | always present |
| `TAURI_SIGNING_PRIVATE_KEY` | `_release-tauri.yml` | Signs desktop updater bundles so installed apps trust updates. | desktop builds fail (declared required) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | `_release-tauri.yml` | Password for that key. | desktop builds fail (declared required) |
| `HOMEBREW_TAP_DEPLOY_KEY` | `_release-publish.yml` | SSH deploy key with write access to the tap. Preferred. | falls back to the token |
| `HOMEBREW_TAP_TOKEN` | `_release-publish.yml` | Token with contents write on the tap. Fallback. | tap update skipped with a warning |
| `MACOS_CERT_P12` | `_release-cli.yml` | Developer ID Application certificate and key (base64 `.p12`). | binaries stay ad-hoc signed |
| `MACOS_CERT_PASSWORD` | `_release-cli.yml` | The `.p12` password. | same |
| `MACOS_KEYCHAIN_PASSWORD` | `_release-cli.yml` | Any string; locks the job's throwaway keychain. | same |
| `NOTARY_KEY_P8`, `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` | `_release-cli.yml` | App Store Connect API key for `notarytool`. | signed but not notarized |
| `BEAGLE_AFFILIATION_PATTERNS` | `ci.yml` `standards` | The patterns the affiliation guard searches for, kept out of the public repo on purpose. | the guard fails in CI (it is required there) |

Fork PRs receive no secrets. The affiliation and commit-email steps are
skipped for them and run again on the push to `main`.

> Note: the header comment in `.github/workflows/release.yml` describes the
> Tauri key as having "no password", while `_release-tauri.yml` requires
> `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and [[RELEASING]] calls the key
> password-protected. Treat the reusable workflow as the truth.

## Signing state by artifact

| Artifact | Signed how | Notarized |
| --- | --- | --- |
| `beagle` and other CLI tarballs (macOS) | Developer ID **when the `MACOS_CERT_*` secrets are set**; ad-hoc otherwise | only with the `NOTARY_*` secrets |
| Desktop apps (`.dmg`) | Tauri's build; no Apple Developer ID step in the workflow | no; casks clear quarantine instead |
| Desktop updater bundles | Tauri updater key (minisign), checked against the public key in each app's `tauri.conf.json` | n/a |
| Linux tarballs, AppImage, deb | not signed | n/a |
| rca web image | not signed | n/a |
| iPhone app | each user's own Apple team, in Xcode | n/a; see [[iOS App Builds]] |

### Current Developer ID status

As of the most recent `beagle-cli` releases, the macOS sign step logs the
warning that the `MACOS_CERT_*` secrets are not set, so **released CLI
binaries are ad-hoc signed**. The signing script and workflow wiring are
in place; adding the secrets turns it on with no code change.

> NEEDS VERIFICATION: this reflects release run logs at the time of
> writing. Check the newest `cli-build` macOS job's annotations to confirm.

## Why Developer ID matters here

`scripts/release/sign-macos.sh` signs each binary with hardened runtime, a
secure timestamp and a **fixed identifier** `dev.beagletools.<bin>`.

```
 ad-hoc signature        = hash of this exact build
                           --> every release is a new program to macOS
 Developer ID signature  = "identifier dev.beagletools.<bin>, signed by team T"
                           --> the same requirement in every release
```

The macOS firewall and the Keychain both remember programs by that
requirement. With ad-hoc signing, each update:

- makes the firewall drop connections to `beagle serve` until **Allow** is
  clicked again;
- would cut the binary off from Keychain items made through the Security
  framework. beagle avoids this by going through `/usr/bin/security`
  instead (see [[Keychain Storage]]).

Never change the identifier once Developer ID signing is on: it is half of
the requirement the firewall and Keychain remember.

## How signing runs in CI

```
 macOS cli build job
   build --> sign-macos.sh:
               no MACOS_CERT_* --> warn, exit 0 (ad-hoc)
               create throwaway keychain, import .p12
               codesign --options runtime --timestamp --identifier dev.beagletools.<bin>
               no NOTARY_* --> warn, exit 0 (signed, not notarized)
               zip, notarytool submit --wait; not Accepted --> fail the job
         --> delete the throwaway keychain (always)
         --> package tarball + .sha256 --> smoke test --> upload
```

A bare executable cannot be stapled, so Gatekeeper looks the notarization
up online.

## Related

- [[Release Pipeline]], [[Homebrew Tap]].
- [[Install and Update#What macOS does after an update]].
- [[Security Model]], [[Keychain Storage]], [[Tailscale and Networking]].
