#!/usr/bin/env bash
# Bump version cleanly, verify formatting/lints/tests, commit, and create an annotated git tag.
#
# Usage:
#   ./scripts/release.sh <semver>   (e.g. ./scripts/release.sh 1.0.0 or 1.0.0-rc.1)
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <version> (e.g. 1.0.0)" >&2
    exit 1
fi

VERSION="${1#v}"
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
    echo "ERROR: '$VERSION' is not a valid SemVer string (expected X.Y.Z or X.Y.Z-rc.1)." >&2
    exit 1
fi

TAG="v${VERSION}"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ -n "$(git status --porcelain)" ]]; then
    echo "ERROR: Working tree is not clean. Commit or stash changes before cutting a release." >&2
    exit 1
fi

if git rev-parse "$TAG" >/dev/null 2>&1; then
    echo "ERROR: Tag '$TAG' already exists." >&2
    exit 1
fi

echo "Bumping Cargo.toml version to $VERSION..."
python3 - "$VERSION" <<'PY'
import pathlib, re, sys
version = sys.argv[1]
p = pathlib.Path("Cargo.toml")
text = p.read_text()
new_text, n = re.subn(r'(?m)^version = "[^"]+"', f'version = "{version}"', text, count=1)
assert n == 1, "Failed to update version in Cargo.toml"
p.write_text(new_text)
PY

echo "Updating Cargo.lock..."
cargo update --workspace --offline >/dev/null 2>&1 || cargo check --quiet

echo "Running pre-release checks (fmt, clippy, tests)..."
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

git add Cargo.toml Cargo.lock
git commit -m "chore(release): ${TAG}"
git tag -a "$TAG" -m "Release ${TAG}"

echo ""
echo "Created release commit and annotated tag: $TAG"
echo "Push to trigger GitHub Actions multi-OS build & GitHub Release:"
echo "  git push origin main --follow-tags"
