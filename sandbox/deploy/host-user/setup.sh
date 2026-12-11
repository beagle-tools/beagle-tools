#!/usr/bin/env bash
# Host-user mode for `beagle sandbox`: podman, its machine and the images
# belong to a separate standard macOS user, not to you. Run it once, with
# sudo, from your own account:
#
#   sudo sandbox/deploy/host-user/setup.sh
#
# It creates (or, run again, checks and repairs):
#   - group and user `beaglesbx`: standard, no password, no login shell, its
#     own primary group (not `staff`, which can list your home);
#   - you as a member of group `beaglesbx`;
#   - /Users/Shared/beagle-sandbox/{runs,tmp}: owned by beaglesbx, mode 2770,
#     with an inherited ACL so files either of you writes stay usable by both;
#   - /etc/sudoers.d/beagle-sandbox: you may run only $PODMAN, only as
#     beaglesbx, without a password; checked with `visudo -c`;
#   - /etc/beagle/sandbox-host-user.toml, which turns host-user mode on;
#   - beaglesbx's podman machine, sharing only /Users/Shared/beagle-sandbox.
#
# It never changes anything of yours: not your home, files or groups other
# than adding you to `beaglesbx`. Undo: see "Host-user mode" in
# sandbox/README.md.
set -euo pipefail

SBX_USER="beaglesbx"
SBX_GROUP="beaglesbx"
PODMAN="${PODMAN:-/opt/homebrew/bin/podman}"
SHARED="/Users/Shared/beagle-sandbox"
CONFIG="/etc/beagle/sandbox-host-user.toml"
SUDOERS="/etc/sudoers.d/beagle-sandbox"
# The variables that cross sudo into podman (credentials for `podman exec
# --env NAME`). Keep in step with KEPT_ENV in sandbox/tui/src/host.rs.
KEEP_ENV="CLAUDE_CODE_OAUTH_TOKEN GH_* GIT_* AWS_*"
# The group's rights on the shared folder, inherited by everything in it.
ACL="list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,readextattr,writeextattr,readsecurity,file_inherit,directory_inherit"

say() { printf '==> %s\n' "$*"; }
warn() { printf 'warn: %s\n' "$*" >&2; }
die() {
  printf 'setup.sh: %s\n' "$*" >&2
  exit 1
}

# --- checks before changing anything -------------------------------------

[ "$(uname -s)" = Darwin ] || die "macOS only"
[ "$(id -u)" -eq 0 ] || die "run it with sudo: sudo $0"
ME="${SUDO_USER:-}"
[ -n "$ME" ] && [ "$ME" != root ] || die "run it with sudo from your own account, not as root"
[[ "$ME" =~ ^[A-Za-z0-9._-]+$ ]] || die "unexpected user name: $ME"
[ "$ME" != "$SBX_USER" ] || die "run it from your own account, not $SBX_USER"
id -u "$ME" >/dev/null || die "no such user: $ME"
case "$PODMAN" in
  /*) ;;
  *) die "PODMAN must be an absolute path: $PODMAN" ;;
esac
[ -x "$PODMAN" ] || die "podman not found at $PODMAN (brew install podman, or PODMAN=/path)"
grep -Eq '^[#@]includedir[[:space:]]+/(private/)?etc/sudoers\.d' /etc/sudoers ||
  die "/etc/sudoers doesn't read /etc/sudoers.d (managed by MDM?); nothing was changed"
for path in "$SHARED" "/Users/$SBX_USER"; do
  [ ! -L "$path" ] || die "$path is a symlink; refusing"
done

# Runs podman as the host user, from a folder it can read.
as_sbx() { (cd / && sudo -u "$SBX_USER" -H -- "$PODMAN" "$@"); }

# The first id from 600 up that no record in $1 uses for key $2.
free_id() {
  local used id=600
  used=$(dscl . -list "$1" "$2" | awk '{print $2}')
  while grep -qx "$id" <<<"$used"; do id=$((id + 1)); done
  echo "$id"
}

# --- group and user --------------------------------------------------------

if dscl . -read "/Groups/$SBX_GROUP" PrimaryGroupID >/dev/null 2>&1; then
  GID=$(dscl . -read "/Groups/$SBX_GROUP" PrimaryGroupID | awk '{print $2}')
  say "group $SBX_GROUP exists (gid $GID)"
else
  GID=$(free_id /Groups PrimaryGroupID)
  say "creating group $SBX_GROUP (gid $GID)"
  dscl . -create "/Groups/$SBX_GROUP"
  dscl . -create "/Groups/$SBX_GROUP" PrimaryGroupID "$GID"
  dscl . -create "/Groups/$SBX_GROUP" RealName "Beagle sandbox"
  dscl . -create "/Groups/$SBX_GROUP" Password '*'
fi

HOME_DIR="/Users/$SBX_USER"
if dscl . -read "/Users/$SBX_USER" UniqueID >/dev/null 2>&1; then
  say "user $SBX_USER exists"
  if dseditgroup -o checkmember -m "$SBX_USER" admin >/dev/null 2>&1; then
    die "$SBX_USER is an admin; it must be a standard user"
  fi
  existing=$(dscl . -read "/Users/$SBX_USER" NFSHomeDirectory | awk '{print $2}')
  [ "$existing" = "$HOME_DIR" ] || die "$SBX_USER's home is $existing, expected $HOME_DIR"
else
  NEW_UID=$(free_id /Users UniqueID)
  say "creating standard user $SBX_USER (uid $NEW_UID, no password, no login shell)"
  dscl . -create "/Users/$SBX_USER"
  dscl . -create "/Users/$SBX_USER" UniqueID "$NEW_UID"
  dscl . -create "/Users/$SBX_USER" RealName "Beagle sandbox"
  dscl . -create "/Users/$SBX_USER" NFSHomeDirectory "$HOME_DIR"
  dscl . -create "/Users/$SBX_USER" Password '*'
fi
dscl . -create "/Users/$SBX_USER" PrimaryGroupID "$GID"
dscl . -create "/Users/$SBX_USER" UserShell /usr/bin/false
install -d -o "$SBX_USER" -g "$SBX_GROUP" -m 0700 "$HOME_DIR"

if dseditgroup -o checkmember -m "$ME" "$SBX_GROUP" >/dev/null 2>&1; then
  say "$ME is in group $SBX_GROUP"
else
  say "adding $ME to group $SBX_GROUP"
  dseditgroup -o edit -a "$ME" -t user "$SBX_GROUP"
fi

# --- the shared folder -------------------------------------------------------

say "shared folder $SHARED"
install -d -o "$SBX_USER" -g "$SBX_GROUP" -m 2770 "$SHARED" "$SHARED/runs" "$SHARED/tmp"
for dir in "$SHARED" "$SHARED/runs" "$SHARED/tmp"; do
  chmod +a "group:$SBX_GROUP allow $ACL" "$dir"
done

# --- the config that turns host-user mode on --------------------------------

say "config $CONFIG"
install -d -o root -g wheel -m 0755 "$(dirname "$CONFIG")"
tmp=$(mktemp "$(dirname "$CONFIG")/.host-user.XXXXXX")
cat >"$tmp" <<EOF
# Written by sandbox/deploy/host-user/setup.sh. Delete it to turn
# host-user mode off; BEAGLE_SANDBOX_HOST_USER=off does so for one shell.
user = "$SBX_USER"
podman = "$PODMAN"
shared = "$SHARED"
EOF
chown root:wheel "$tmp"
chmod 0644 "$tmp"
mv -f "$tmp" "$CONFIG"

# --- sudoers: only podman, only as the host user ---------------------------

say "sudoers rule $SUDOERS"
# sudo skips files whose name has a dot, so the temp file is never live.
tmp=$(mktemp /etc/sudoers.d/.beagle-sandbox.XXXXXX)
cat >"$tmp" <<EOF
# Written by sandbox/deploy/host-user/setup.sh (beagle sandbox host-user mode).
# $ME may run $PODMAN as $SBX_USER, and nothing else, without a password.
# HOME is $SBX_USER's; only credential variables for podman exec --env cross.
Defaults>$SBX_USER always_set_home
Defaults>$SBX_USER env_keep += "$KEEP_ENV"
$ME ALL=(${SBX_USER}) NOPASSWD: ${PODMAN}
EOF
chown root:wheel "$tmp"
chmod 0440 "$tmp"
if ! visudo -c -f "$tmp" >/dev/null; then
  rm -f "$tmp"
  die "the sudoers rule didn't validate; nothing was installed"
fi
mv -f "$tmp" "$SUDOERS"
if ! visudo -c >/dev/null; then
  rm -f "$SUDOERS"
  die "sudoers failed validation with the rule in place; removed $SUDOERS"
fi

# --- the host user's podman machine -----------------------------------------

if as_sbx machine inspect >/dev/null 2>&1; then
  say "$SBX_USER's podman machine exists (doctor checks what it can see)"
else
  say "creating $SBX_USER's podman machine, sharing only $SHARED (downloads a VM image)"
  as_sbx machine init --volume "$SHARED:$SHARED"
fi

# --- read-only checks --------------------------------------------------------

if dsmemberutil checkmembership -U "$SBX_USER" -G staff | grep -q 'is a member'; then
  warn "$SBX_USER is in group staff, which can list your home"
fi
mode=$(stat -f %Lp "/Users/$ME" 2>/dev/null || echo "?")
case "$mode" in
  *[1-7]) warn "/Users/$ME is mode $mode: other users can read it (chmod o-rwx /Users/$ME)" ;;
esac

cat <<EOF

Done. Next, as $ME (not with sudo):
  1. Log out and back in (or reboot), so group $SBX_GROUP applies to you.
  2. sudo -n -u $SBX_USER -H $PODMAN machine start
  3. beagle sandbox image build      (the images now live in $SBX_USER's machine)
  4. beagle sandbox doctor           (runtime user: $SBX_USER; the machine can't read your home)
EOF
