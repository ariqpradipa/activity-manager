#!/usr/bin/env bash
# Update nix/release.json with a release version and Nix SRI hashes converted from hex SHA-256.
#
# Usage:
#   ./scripts/update-nix-release.sh <version> \
#     <linux_x86_64_sha256> <linux_arm64_sha256> <macos_arm64_sha256> <macos_x86_64_sha256>
set -euo pipefail

if [[ $# -ne 5 ]]; then
    echo "Usage: $0 <version> <linux_x86_64_sha256> <linux_arm64_sha256> <macos_arm64_sha256> <macos_x86_64_sha256>" >&2
    exit 1
fi

VERSION="${1#v}"
LINUX_X86_64_SHA="$2"
LINUX_ARM64_SHA="$3"
MACOS_ARM64_SHA="$4"
MACOS_X86_64_SHA="$5"

for sha in "$LINUX_X86_64_SHA" "$LINUX_ARM64_SHA" "$MACOS_ARM64_SHA" "$MACOS_X86_64_SHA"; do
    if [[ ! "$sha" =~ ^[0-9a-f]{64}$ ]]; then
        echo "ERROR: Invalid SHA-256 checksum: $sha" >&2
        exit 1
    fi
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_PATH="$ROOT_DIR/nix/release.json"

python3 - "$OUT_PATH" "$VERSION" \
    "$LINUX_X86_64_SHA" "$LINUX_ARM64_SHA" "$MACOS_ARM64_SHA" "$MACOS_X86_64_SHA" <<'PY'
import base64, json, pathlib, sys

out_path = pathlib.Path(sys.argv[1])
version = sys.argv[2]
lin_x64, lin_arm64, mac_arm64, mac_x64 = sys.argv[3:7]

def to_sri(hex_sha: str) -> str:
    return "sha256-" + base64.b64encode(bytes.fromhex(hex_sha)).decode("ascii")

data = {
    "version": version,
    "hashes": {
        "x86_64-linux": to_sri(lin_x64),
        "aarch64-linux": to_sri(lin_arm64),
        "aarch64-darwin": to_sri(mac_arm64),
        "x86_64-darwin": to_sri(mac_x64),
    },
}

out_path.parent.mkdir(parents=True, exist_ok=True)
out_path.write_text(json.dumps(data, indent=2) + "\n")
PY

echo "Updated $OUT_PATH to v${VERSION}"
