#!/bin/bash
set -euo pipefail
project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bundle_app="$project_dir/target/release/bundle/macos/SampleVault.app"
version="$(cd "$project_dir" && node -p "require('./package.json').version")"
output_dir="$project_dir/target/release/bundle/dmg"
mkdir -p "$output_dir"
[[ -d "$bundle_app" ]] || { echo 'Build the release .app first.' >&2; exit 1; }
staging_dir="$(mktemp -d "${TMPDIR:-/tmp}/samplevault-package.XXXXXX")"
trap 'rm -rf "$staging_dir"' EXIT
ditto "$bundle_app" "$staging_dir/SampleVault.app"
ln -s /Applications "$staging_dir/Applications"
# Sign the copied bundle outside file-provider managed folders. Clear only signing
# detritus; do not remove quarantine or other security attributes.
xattr -dr com.apple.FinderInfo "$staging_dir/SampleVault.app" 2>/dev/null || true
xattr -dr com.apple.ResourceFork "$staging_dir/SampleVault.app" 2>/dev/null || true
codesign --force --sign "${MACOS_SIGNING_IDENTITY:--}" --identifier studio.samplevault.desktop "$staging_dir/SampleVault.app"
codesign --verify --deep --strict "$staging_dir/SampleVault.app"
image="$output_dir/SampleVault_${version}_$(uname -m).dmg"
# No Finder scripting, mounted window layout, or GUI automation.
hdiutil create -volname SampleVault -srcfolder "$staging_dir" -ov -format UDZO "$image"
hdiutil verify "$image"
(cd "$output_dir" && shasum -a 256 "$(basename "$image")") > "$image.sha256"
printf 'Packaged %s\n' "$image"
