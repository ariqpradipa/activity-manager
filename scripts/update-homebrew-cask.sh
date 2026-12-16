#!/usr/bin/env bash
# Update Casks/activity-manager.rb with a release version and macOS DMG SHA-256 checksums.
#
# Usage:
#   ./scripts/update-homebrew-cask.sh <version> <arm64_sha256> <x86_64_sha256>
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "Usage: $0 <version> <arm64_sha256> <x86_64_sha256>" >&2
    exit 1
fi

VERSION="${1#v}"
ARM64_SHA="$2"
X86_64_SHA="$3"

for sha in "$ARM64_SHA" "$X86_64_SHA"; do
    if [[ ! "$sha" =~ ^[0-9a-f]{64}$ ]]; then
        echo "ERROR: Invalid SHA-256 checksum: $sha" >&2
        exit 1
    fi
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CASK_PATH="$ROOT_DIR/Casks/activity-manager.rb"

python3 - "$CASK_PATH" "$VERSION" "$ARM64_SHA" "$X86_64_SHA" <<'PY'
import pathlib, re, sys

cask_path = pathlib.Path(sys.argv[1])
version, arm_sha, intel_sha = sys.argv[2], sys.argv[3], sys.argv[4]
text = cask_path.read_text()

text, n1 = re.subn(r'(?m)^  version "[^"]+"$', f'  version "{version}"', text, count=1)
text, n2 = re.subn(r'(?m)^  sha256 arm:\s+"[0-9a-f]{64}",$', f'  sha256 arm:   "{arm_sha}",', text, count=1)
text, n3 = re.subn(r'(?m)^         intel:\s+"[0-9a-f]{64}"$', f'         intel: "{intel_sha}"', text, count=1)

assert n1 == 1 and n2 == 1 and n3 == 1, f"Failed to update cask fields: {n1}, {n2}, {n3}"
cask_path.write_text(text)
PY

echo "Updated $CASK_PATH to v${VERSION}"
