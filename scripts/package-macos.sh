#!/bin/bash
set -euo pipefail
project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bundle_app="$project_dir/target/release/bundle/macos/R9-CLOUD.app"
version="$(cd "$project_dir" && node -p "require('./package.json').version")"
output_dir="$project_dir/target/release/bundle/dmg"
mkdir -p "$output_dir"
[[ -d "$bundle_app" ]] || { echo 'Build the release .app first.' >&2; exit 1; }
staging_dir="$(mktemp -d "${TMPDIR:-/tmp}/r9-cloud-package.XXXXXX")"
trap 'rm -rf "$staging_dir"' EXIT
ditto "$bundle_app" "$staging_dir/R9-CLOUD.app"
ln -s /Applications "$staging_dir/Applications"
# Sign the copied bundle outside file-provider managed folders. Clear only signing
# detritus; do not remove quarantine or other security attributes.
xattr -dr com.apple.FinderInfo "$staging_dir/R9-CLOUD.app" 2>/dev/null || true
xattr -dr com.apple.ResourceFork "$staging_dir/R9-CLOUD.app" 2>/dev/null || true
codesign --force --sign "${MACOS_SIGNING_IDENTITY:--}" --identifier studio.samplevault.desktop "$staging_dir/R9-CLOUD.app"
codesign --verify --deep --strict "$staging_dir/R9-CLOUD.app"
image="$output_dir/R9-CLOUD_${version}_$(uname -m).dmg"
# No Finder scripting, mounted window layout, or GUI automation.
hdiutil create -volname "R9 CLOUD" -srcfolder "$staging_dir" -ov -format UDZO "$image"
hdiutil verify "$image"
(cd "$output_dir" && shasum -a 256 "$(basename "$image")") > "$image.sha256"
printf 'Packaged %s\n' "$image"
