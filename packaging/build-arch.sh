#!/usr/bin/env bash
# Builds the five LUWE SDK Arch packages from this checkout with makepkg and
# creates the signed (when a signing key is provided) local package repository.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="${1:-$ROOT/target/arch}"

if [[ "${EUID:-$(id -u)}" -eq 0 ]]; then
    echo "makepkg cannot run as root; run as a regular user" >&2
    exit 1
fi
for tool in makepkg repo-add python3 cargo sha256sum; do
    command -v "$tool" >/dev/null || {
        echo "required tool missing: $tool" >&2
        exit 1
    }
done

VERSION=$(python3 - "$ROOT/crates/luwe-sdk-locale/Cargo.toml" <<'PY'
import sys, tomllib
print(tomllib.load(open(sys.argv[1], 'rb'))['package']['version'])
PY
)
PKGBUILD_VERSION=$(sed -n 's/^pkgver=//p' "$ROOT/packaging/PKGBUILD")
if [[ "$VERSION" != "$PKGBUILD_VERSION" ]]; then
    echo "PKGBUILD pkgver $PKGBUILD_VERSION differs from crate version $VERSION" >&2
    exit 1
fi

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/repo/packaging"
cp -a "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" "$WORK/repo/"
cp -a "$ROOT/crates" "$ROOT/data" "$ROOT/docs" "$WORK/repo/"
for file in PKGBUILD generate-data.sh tzdb-zones.py cargo-config.toml vendor-checksums.py arch-baseline.env; do
    cp -a "$ROOT/packaging/$file" "$WORK/repo/packaging/"
done

args=(-f --nodeps --nocheck)
if [[ -n "${LUWE_SDK_SIGNING_KEY:-}" ]]; then
    args+=(--sign --key "$LUWE_SDK_SIGNING_KEY")
fi

(
    cd "$WORK/repo/packaging"
    PKGDEST="$OUT" PKGEXT=".pkg.tar.zst" makepkg "${args[@]}"
)

(
    cd "$OUT"
    sha256sum luwe-sdk-*.pkg.tar.zst > SHA256SUMS
)

repo_args=()
if [[ -n "${LUWE_SDK_SIGNING_KEY:-}" ]]; then
    repo_args+=(-s -k "$LUWE_SDK_SIGNING_KEY")
fi
(
    cd "$OUT"
    repo-add "${repo_args[@]}" luwe-sdk.db.tar.gz luwe-sdk-*.pkg.tar.zst
)

echo "Built packages in $OUT"
