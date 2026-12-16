#!/usr/bin/env bash
# Checks the supported first-install baseline, toolchain and GTK versions from
# C-39. With LUWE_SDK_REQUIRE_SNAPSHOT=1 (CI) it also proves that pacman actually
# resolves against the declared Arch Linux Archive snapshot. Environment
# overrides exist so CI can prove each rejection path.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BASELINE="$ROOT/packaging/arch-baseline.env"
PKGBUILD="$ROOT/packaging/PKGBUILD"
WORKFLOW="$ROOT/.github/workflows/ci.yml"

fail() {
    echo "unsupported: $*" >&2
    exit 1
}

[[ -f "$BASELINE" ]] || fail "missing packaging/arch-baseline.env"
# shellcheck disable=SC1090
. "$BASELINE"

arch=${LUWE_SDK_ARCH_OVERRIDE:-$(uname -m)}
[[ "$arch" == "x86_64" ]] || fail "architecture $arch is not the official Arch Linux x86_64 target"

distro_id=${LUWE_SDK_PLATFORM_ID:-}
if [[ -z "$distro_id" ]]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    distro_id=${ID:-}
    distro_name=${NAME:-}
else
    distro_name=${LUWE_SDK_PLATFORM_NAME:-Arch Linux}
fi
[[ "$distro_id" == "arch" ]] || fail "distribution $distro_id is not Arch Linux"
[[ "$distro_name" != *ARM* ]] || fail "Arch Linux ARM is a separate project and is not supported"

repos=${LUWE_SDK_REPOS_OVERRIDE:-$(pacman-conf --repo-list 2>/dev/null || true)}
[[ -n "$repos" ]] || fail "cannot read the enabled pacman repositories"
for repo in $ARCH_BASELINE_REPOS; do
    printf '%s\n' "$repos" | grep -qx "$repo" ||
        fail "declared baseline repository $repo is not enabled"
done

command -v vercmp >/dev/null || fail "vercmp (pacman) is required"

gtk_min=$(sed -n 's/^_gtk4_min=//p' "$PKGBUILD")
[[ -n "$gtk_min" ]] || fail "PKGBUILD does not declare _gtk4_min"
if [[ -n "${LUWE_SDK_GTK_OVERRIDE:-}" ]]; then
    gtk_available=$LUWE_SDK_GTK_OVERRIDE
else
    gtk_available=$(pacman -Si gtk4 2>/dev/null | awk '/^Version/ {print $3; exit}')
fi
[[ -n "$gtk_available" ]] || fail "cannot read gtk4 from the baseline repositories"
if [[ "$(vercmp "$gtk_available" "$gtk_min")" -lt 0 ]]; then
    fail "baseline gtk4 $gtk_available is below the PKGBUILD minimum $gtk_min"
fi

rust_min=$(sed -n 's/^_rust_min=//p' "$PKGBUILD")
[[ -n "$rust_min" ]] || fail "PKGBUILD does not declare _rust_min"
rustc_version=${LUWE_SDK_RUSTC_OVERRIDE:-$(rustc --version | awk '{print $2}')}
if [[ "$(vercmp "$rustc_version" "$rust_min")" -lt 0 ]]; then
    fail "Rust $rustc_version is below the PKGBUILD minimum $rust_min"
fi

pkgbuild_arch=$(sed -n "s/^arch=('\(.*\)')/\1/p" "$PKGBUILD")
[[ "$pkgbuild_arch" == "x86_64" ]] || fail "PKGBUILD targets $pkgbuild_arch instead of x86_64"

image_date=${ARCH_BASELINE_IMAGE##*-}
image_date=${image_date%%.*}
snapshot_digits=${ARCH_BASELINE_SNAPSHOT//\//}
[[ "$image_date" == "$snapshot_digits" ]] || fail "baseline image date $image_date differs from snapshot $ARCH_BASELINE_SNAPSHOT"
if [[ -f "$WORKFLOW" ]]; then
    grep -Fq "$ARCH_BASELINE_IMAGE" "$WORKFLOW" ||
        fail "CI workflow does not use the declared baseline image $ARCH_BASELINE_IMAGE"
    grep -Fq "archive.archlinux.org/repos/$ARCH_BASELINE_SNAPSHOT/" "$WORKFLOW" ||
        fail "CI workflow does not pin pacman to the declared Arch Linux Archive snapshot $ARCH_BASELINE_SNAPSHOT"
fi

if [[ "${LUWE_SDK_REQUIRE_SNAPSHOT:-0}" == "1" ]]; then
    mirror_base="https://archive.archlinux.org/repos/$ARCH_BASELINE_SNAPSHOT"
    if [[ -n "${LUWE_SDK_SERVERS_OVERRIDE:-}" ]]; then
        servers=$LUWE_SDK_SERVERS_OVERRIDE
    else
        servers=""
        for repo in $ARCH_BASELINE_REPOS; do
            servers+=$(pacman-conf --repo="$repo" 2>/dev/null | sed -n 's/^Server = //p')$'\n'
        done
    fi
    [[ -n "${servers//[$'\n ']/}" ]] || fail "cannot read the configured pacman servers"
    while IFS= read -r server; do
        [[ -z "$server" ]] && continue
        [[ "$server" == "$mirror_base/"* ]] ||
            fail "pacman server $server is not the declared Arch Linux Archive snapshot $ARCH_BASELINE_SNAPSHOT"
    done <<<"$servers"

    gtk_candidate=$(pacman -Si gtk4 2>/dev/null | awk '/^Version/ {print $3; exit}')
    [[ -n "$gtk_candidate" ]] || fail "cannot read gtk4 from the pinned snapshot"
    [[ "$gtk_available" == "$gtk_candidate" ]] ||
        fail "gtk4 $gtk_available is not the pinned snapshot candidate $gtk_candidate"
    gtk_installed=$(pacman -Q gtk4 2>/dev/null | awk '{print $2}' || true)
    if [[ -n "$gtk_installed" && "$gtk_installed" != "$gtk_candidate" ]]; then
        fail "installed gtk4 $gtk_installed differs from the pinned snapshot candidate $gtk_candidate"
    fi

    rust_candidate=$(pacman -Si rust 2>/dev/null | awk '/^Version/ {print $3; exit}')
    [[ -n "$rust_candidate" ]] || fail "cannot read rust from the pinned snapshot"
    rust_installed=$(pacman -Q rust 2>/dev/null | awk '{print $2}' || true)
    [[ "$rust_installed" == "$rust_candidate" ]] ||
        fail "installed rust ${rust_installed:-<missing>} differs from the pinned snapshot candidate $rust_candidate"
    expected_rustc=${rust_candidate#*:}
    expected_rustc=${expected_rustc%%-*}
    [[ "$rustc_version" == "$expected_rustc" ]] ||
        fail "rustc $rustc_version does not match the pinned snapshot rust $expected_rustc"
fi

echo "platform ok: Arch Linux x86_64, baseline $ARCH_BASELINE_SNAPSHOT (${ARCH_BASELINE_REPOS}), gtk4 $gtk_available >= $gtk_min, rustc $rustc_version >= $rust_min"
