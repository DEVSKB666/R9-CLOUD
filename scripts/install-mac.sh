#!/bin/bash
# Installs or updates R9 CLOUD on macOS from GitHub Releases, in one command:
#
#   curl -fsSL https://raw.githubusercontent.com/DEVSKB666/R9-CLOUD/main/scripts/install-mac.sh | bash
#
# The app is not signed by Apple, so a .dmg opened from a browser is blocked by
# Gatekeeper ("damaged"). A file fetched with curl is not quarantined, and the
# installed app is cleared of the quarantine flag, so it opens normally.
# R9_CHANNEL=stable installs the newest stable release; the default is the
# newest build of any channel (beta builds come out on every change).
set -euo pipefail

REPO="DEVSKB666/R9-CLOUD"
APP="/Applications/R9-CLOUD.app"
CHANNEL="${R9_CHANNEL:-beta}"
API="https://api.github.com/repos/$REPO/releases"

if [ "$CHANNEL" = "stable" ]; then
  RELEASES=$(curl -fsSL -H "Accept: application/vnd.github+json" "$API/latest")
else
  RELEASES=$(curl -fsSL -H "Accept: application/vnd.github+json" "$API?per_page=10")
fi
# Releases are listed newest first; take the first universal .dmg.
URL=$(printf '%s' "$RELEASES" | grep -o '"browser_download_url": *"[^"]*_universal\.dmg"' | head -n 1 | sed -E 's/.*"(https[^"]+)"$/\1/')
if [ -z "$URL" ]; then
  echo "No macOS installer found in $REPO releases." >&2
  exit 1
fi

WORK=$(mktemp -d)
MOUNT="$WORK/mount"
cleanup() {
  hdiutil detach -quiet "$MOUNT" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "Downloading $(basename "$URL")"
curl -fL --progress-bar -o "$WORK/R9-CLOUD.dmg" "$URL"
mkdir -p "$MOUNT"
# The image carries the R9 CLOUD license agreement, which attach waits on;
# running this installer accepts it (said above), so it is answered here.
echo "By installing you accept the R9 CLOUD license (shown in the app's About page)."
hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT" "$WORK/R9-CLOUD.dmg" < <(yes) > /dev/null
SOURCE=$(find "$MOUNT" -maxdepth 1 -name "*.app" -print -quit)
if [ -z "$SOURCE" ]; then
  echo "The installer has no app inside." >&2
  exit 1
fi

# Close the running app so its files can be replaced.
osascript -e 'tell application id "com.r9clubradio.r9cloud" to quit' >/dev/null 2>&1 || true

echo "Installing to $APP"
ditto "$SOURCE" "$WORK/R9-CLOUD.app"
if [ -w /Applications ] && { [ ! -e "$APP" ] || [ -w "$APP" ]; }; then
  rm -rf "$APP"
  mv "$WORK/R9-CLOUD.app" "$APP"
  xattr -dr com.apple.quarantine "$APP" 2>/dev/null || true
else
  sudo rm -rf "$APP"
  sudo mv "$WORK/R9-CLOUD.app" "$APP"
  sudo xattr -dr com.apple.quarantine "$APP" 2>/dev/null || true
fi

echo "R9 CLOUD is installed. It updates itself from now on."
open "$APP"
