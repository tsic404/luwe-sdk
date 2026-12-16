#!/usr/bin/env bash
# Failure-path checks against the installed signed Arch packages.
# Run as root in the package job after the install and consumer steps.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
ARTIFACTS=$(cd "${1:?usage: verify-failure-paths.sh <artifact-dir>}" && pwd)
DATA_ROOT=/usr/share/luwe-sdk/data
VENDOR=/usr/share/luwe-sdk/cargo/vendor

[[ "${EUID:-$(id -u)}" -eq 0 ]] || {
    echo "failure-path checks must run as root" >&2
    exit 1
}
[[ -d "$DATA_ROOT" && -d "$VENDOR" ]] || {
    echo "installed SDK packages are required for failure-path checks" >&2
    exit 1
}

WORK=$(mktemp -d)
# pacman downloads as an unprivileged user, so the temporary tree must be
# traversable when a file:// repository is exercised from it.
chmod 755 "$WORK"
trap 'rm -rf "$WORK"' EXIT

expect_failure() {
    local description="$1"
    shift
    if "$@" >"$WORK/out.log" 2>&1; then
        echo "expected failure was accepted: $description" >&2
        cat "$WORK/out.log" >&2
        exit 1
    fi
    echo "failure path ok: $description"
}

expect_signature_failure() {
    local description="$1"
    shift
    if "$@" >"$WORK/out.log" 2>&1; then
        echo "expected failure was accepted: $description" >&2
        cat "$WORK/out.log" >&2
        exit 1
    fi
    if ! grep -qi "signature" "$WORK/out.log"; then
        echo "failure path failed for a non-signature reason: $description" >&2
        cat "$WORK/out.log" >&2
        exit 1
    fi
    echo "failure path ok: $description"
}

# Unsupported platform, architecture, repository set, Rust and GTK baselines,
# and a pacman source that is not the declared Arch Linux Archive snapshot.
for override in \
    "LUWE_SDK_PLATFORM_ID=debian" \
    "LUWE_SDK_ARCH_OVERRIDE=aarch64" \
    "LUWE_SDK_REPOS_OVERRIDE=core" \
    "LUWE_SDK_RUSTC_OVERRIDE=1.70.0" \
    "LUWE_SDK_GTK_OVERRIDE=4.6.0"; do
    # shellcheck disable=SC2086
    expect_failure "rejects $override" env $override packaging/check-platform.sh
done
expect_failure "rejects a rolling mirror instead of the declared snapshot" \
    env LUWE_SDK_REQUIRE_SNAPSHOT=1 \
    LUWE_SDK_SERVERS_OVERRIDE='https://geo.mirror.pkgbuild.com/$repo/os/$arch' \
    packaging/check-platform.sh

# Missing and corrupted package signatures must be rejected by pacman.
# Arch's default LocalFileSigLevel is Optional, so require it in a temporary
# configuration instead of changing the system configuration.
local_conf="$WORK/pacman.local.conf"
cp /etc/pacman.conf "$local_conf"
sed -i 's/^LocalFileSigLevel.*/LocalFileSigLevel = Required/' "$local_conf"
package=$(find "$ARTIFACTS" -maxdepth 1 -name 'luwe-sdk-locale-dev-*.pkg.tar.zst' | head -n1)
missing="$WORK/$(basename "$package")"
cp "$package" "$missing"
expect_signature_failure "pacman rejects a package with no signature" \
    pacman --config "$local_conf" -U --noconfirm --noprogressbar "$missing"
cp "$package" "$WORK/tampered.pkg.tar.zst"
cp "$package.sig" "$WORK/tampered.pkg.tar.zst.sig"
printf '0' >>"$WORK/tampered.pkg.tar.zst"
expect_signature_failure "pacman rejects a package with an invalid signature" \
    pacman --config "$local_conf" -U --noconfirm --noprogressbar "$WORK/tampered.pkg.tar.zst"

# An invalid repository database signature must stop synchronisation.
repo="$WORK/repo"
mkdir -p "$repo"
cp -a "$ARTIFACTS"/luwe-sdk-*.pkg.tar.zst "$ARTIFACTS"/luwe-sdk-*.pkg.tar.zst.sig "$repo/" 2>/dev/null || true
cp -a "$ARTIFACTS"/luwe-sdk.db.tar.gz "$repo/luwe-sdk-tampered.db.tar.gz"
cp -a "$ARTIFACTS"/luwe-sdk.files.tar.gz "$repo/luwe-sdk-tampered.files.tar.gz"
cp -a "$ARTIFACTS"/luwe-sdk.db.tar.gz.sig "$repo/luwe-sdk-tampered.db.tar.gz.sig"
ln -sf luwe-sdk-tampered.db.tar.gz "$repo/luwe-sdk-tampered.db"
ln -sf luwe-sdk-tampered.files.tar.gz "$repo/luwe-sdk-tampered.files"
ln -sf luwe-sdk-tampered.db.tar.gz.sig "$repo/luwe-sdk-tampered.db.sig"
printf 'tampered' >"$repo/luwe-sdk-tampered.db.tar.gz.sig"
tampered_conf="$WORK/pacman.tampered.conf"
cp /etc/pacman.conf "$tampered_conf"
cat >>"$tampered_conf" <<EOF
[luwe-sdk-tampered]
SigLevel = Required DatabaseRequired
Server = file://$repo
EOF
expect_signature_failure "pacman rejects an invalid repository database signature" \
    pacman --config "$tampered_conf" -Syy --noconfirm
rm -f /var/lib/pacman/sync/luwe-sdk-tampered*

# A corrupt data manifest must stop context creation.
cp -a "$DATA_ROOT" "$WORK/data-backup"
cp -a "$ROOT/examples/headless_consumer" "$WORK/consumer"
(
    cd "$WORK/consumer"
    cargo build --offline --quiet
)
version=$(ls "$DATA_ROOT/cldr" | head -n1)
printf 'tampered\n' >>"$DATA_ROOT/cldr/$version/manifest.txt"
expect_failure "corrupt CLDR manifest stops context creation" \
    "$WORK/consumer/target/debug/luwe-sdk-headless-consumer"
rm -rf "$DATA_ROOT"
mkdir -p "$DATA_ROOT"
cp -a "$WORK/data-backup"/. "$DATA_ROOT"/

# A missing vendored crate must stop the offline build.
crate=$(ls "$VENDOR" | grep '^luwe-sdk-locale-' | head -n1)
mv "$VENDOR/$crate" "$WORK/$crate"
rm -rf "$WORK/consumer/target"
expect_failure "offline build fails when a vendored crate is missing" \
    sh -c "cd '$WORK/consumer' && cargo build --offline --quiet"
mv "$WORK/$crate" "$VENDOR/$crate"

echo "failure-path checks passed"
