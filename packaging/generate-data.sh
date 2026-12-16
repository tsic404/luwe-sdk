#!/usr/bin/env bash
# Generates the pinned ICU4X CLDR blobs and rewrites the data manifests.
#
# The repository never stores generated binaries: this script is the single
# entry point used by developers, the Arch PKGBUILD and CI. It embeds the
# datagen marker/locale matrix from the frozen design and pins one datagen tag
# per CLDR release, together with the sha256 of every downloaded source.
#
# Usage:
#   generate-data.sh [all]            # every stage (default)
#   generate-data.sh fetch            # download and verify the pinned sources
#   generate-data.sh extract          # unpack the CLDR JSON trees
#   generate-data.sh datagen [TAG]    # build one or both pinned datagen binaries
#   generate-data.sh blobs [VER...]   # generate blobs + rewrite manifests
#   generate-data.sh tzdb [VER...]    # compile IANA tzdata and write zone tables
#
# Environment:
#   LUWE_SDK_DATA_ROOT     data root to write (default: <repo>/data)
#   LUWE_SDK_DATA_CACHE    offline cache directory (default: <repo>/.cache/luwe-sdk-data)
#   LUWE_SDK_DATA_OFFLINE  set to 1 to forbid network access (cache must be complete)
set -euo pipefail

START=$(date +%s)

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
data_root=${LUWE_SDK_DATA_ROOT:-"$repo_root/data"}
cache_root=${LUWE_SDK_DATA_CACHE:-"$repo_root/.cache/luwe-sdk-data"}

die() {
    printf 'generate-data: %s\n' "$*" >&2
    exit 1
}

# CI restores this cache as root and then drops to the build user; fall back to a
# user-writable cache so generation still works without a privileged ownership fix.
if ! mkdir -p "$cache_root" 2>/dev/null || [ ! -w "$cache_root" ]; then
    cache_root="${XDG_CACHE_HOME:-$HOME/.cache}/luwe-sdk-data"
    mkdir -p "$cache_root" || die "cannot create a writable data cache"
    printf 'generate-data: using user cache %s\n' "$cache_root" >&2
fi
offline=${LUWE_SDK_DATA_OFFLINE:-0}

stamp() {
    printf '[%s +%ss] generate-data: %s\n' "$(date +%H:%M:%S)" "$(( $(date +%s) - START ))" "$*" >&2
}

ARCHIVES="$cache_root/archives"
mkdir -p "$ARCHIVES"

# Frozen datagen marker set (ADR-002 / C-36).
MARKERS=(
    DecimalSymbolsV1 DecimalDigitsV1 PluralsCardinalV1
    DatetimePatternsTimeV1 DatetimePatternsDateGregorianV1 DatetimePatternsGlueV1
    DatetimeNamesMonthGregorianV1 DatetimeNamesWeekdayV1 DatetimeNamesDayperiodV1
    DatetimeNamesYearGregorianV1 CalendarWeekV1 CalendarPreferredV1
    LocaleLikelySubtagsLanguageV1 LocaleParentsV1 LocaleScriptDirectionV1
)

# Frozen locale set: the tags listed in the pinned locales.txt plus the
# fallback roots CLDR needs for them.
LOCALES=(en en-GB de de-CH fr zh zh-Hans)

# CLDR version | datagen tag | ICU4X release
SPECS=(
    "48.2.3|icu@2.3.0|2.3.0"
    "49.0.0|icu@2.4.0|2.4.0"
)

# IANA tzdata releases shipped as separate, co-installable zone tables.
TZDB_SPECS=(2024a 2025b)

# Pinned source digests (mirrored in packaging/PKGBUILD source=()/sha256sums).
sha_for() {
    case "$1" in
        "https://github.com/unicode-org/cldr-json/releases/download/48.2.3/cldr-48.2.3-json-full.zip")
            printf '%s\n' d580253a99baea84f7fc361b91a73023f2268331a1671244cf8180b4e008e0e4 ;;
        "https://github.com/unicode-org/cldr-json/releases/download/49.0.0/cldr-49.0.0-json-full.zip")
            printf '%s\n' 3b1f5d684d29c541d3acf91fe834b3fe36ae0f34775e3ee50e93558bf14ca174 ;;
        "https://codeload.github.com/unicode-org/icu4x/tar.gz/refs/tags/icu%402.3.0")
            printf '%s\n' 932bdb9389bb3e320f81fab12cfe804a04b8fd91a7e220980a4ef6e671ff29a5 ;;
        "https://codeload.github.com/unicode-org/icu4x/tar.gz/refs/tags/icu%402.4.0")
            printf '%s\n' a21796945e1f797157d18bba04a0458a4eb9e93e215e99fe654679f8ee9142d7 ;;
        "https://data.iana.org/time-zones/releases/tzdata2024a.tar.gz")
            printf '%s\n' 0d0434459acbd2059a7a8da1f3304a84a86591f6ed69c6248fffa502b6edffe3 ;;
        "https://data.iana.org/time-zones/releases/tzdata2025b.tar.gz")
            printf '%s\n' 11810413345fc7805017e27ea9fa4885fd74cd61b2911711ad038f5d28d71474 ;;
        *)
            die "no pinned sha256 for $1" ;;
    esac
}

digest() {
    sha256sum "$1" | cut -d' ' -f1
}

fetch() {
    local url=$1 dest=$2
    local expected
    expected=$(sha_for "$url")
    if [ -f "$dest" ]; then
        if [ "$(digest "$dest")" = "$expected" ]; then
            return
        fi
        stamp "discarding $dest (digest mismatch)"
        rm -f "$dest"
    fi
    if [ "$offline" = "1" ]; then
        die "offline mode: missing $dest (expected from $url)"
    fi
    stamp "downloading $url"
    curl --fail --location --show-error --progress-bar \
        --connect-timeout 30 --max-time 2400 --retry 3 --retry-delay 5 \
        --output "$dest.part" "$url" ||
        die "cannot download $url; place the file at $dest or provide LUWE_SDK_DATA_CACHE"
    [ "$(digest "$dest.part")" = "$expected" ] ||
        die "sha256 mismatch for $url (expected $expected)"
    mv "$dest.part" "$dest"
}

cldr_archive() {
    local version=$1
    printf '%s/cldr-%s-json-full.zip\n' "$ARCHIVES" "$version"
}

cldr_root() {
    local version=$1
    local root="$cache_root/cldr/$version"
    if [ -d "$root/cldr-core" ]; then
        printf '%s\n' "$root"
        return
    fi
    local archive
    archive=$(cldr_archive "$version")
    fetch "https://github.com/unicode-org/cldr-json/releases/download/$version/cldr-$version-json-full.zip" "$archive"
    stamp "extracting CLDR $version"
    mkdir -p "$root"
    bsdtar -xf "$archive" -C "$root"
    [ -d "$root/cldr-core" ] || die "CLDR archive did not contain $root/cldr-core"
    printf '%s\n' "$root"
}

datagen_binary() {
    local tag=$1 release=$2
    local bin="$cache_root/datagen/$tag/icu4x-datagen"
    if [ -x "$bin" ]; then
        printf '%s\n' "$bin"
        return
    fi
    local parent="$cache_root/src/$tag"
    local source="$parent/icu4x-icu-$release"
    if [ ! -d "$source" ]; then
        local archive="$ARCHIVES/icu4x-$release.tar.gz"
        fetch "https://codeload.github.com/unicode-org/icu4x/tar.gz/refs/tags/icu%40$release" "$archive"
        stamp "unpacking ICU4X $release"
        mkdir -p "$parent"
        bsdtar -xf "$archive" -C "$parent"
    fi
    [ -d "$source" ] || die "ICU4X source for $tag is missing; provide $ARCHIVES/icu4x-$release.tar.gz"
    stamp "building datagen $tag"
    CARGO_TARGET_DIR="$cache_root/target/$tag" \
        cargo build --release --locked -p icu4x-datagen --manifest-path "$source/Cargo.toml" >&2
    mkdir -p "$(dirname "$bin")"
    cp "$cache_root/target/$tag/release/icu4x-datagen" "$bin"
    printf '%s\n' "$bin"
}

write_manifest() {
    local dir=$1 kind=$2 version=$3 generator=$4
    shift 4
    local manifest="$dir/manifest.txt"
    {
        printf 'luwe-sdk-data 1\n'
        printf 'kind %s\n' "$kind"
        printf 'version %s\n' "$version"
        if [ -n "$generator" ]; then
            printf 'generator %s\n' "$generator"
        fi
        local file
        for file in "$@"; do
            printf 'file %s %s\n' "$file" "$(digest "$dir/$file")"
        done
    } >"$manifest"
    (cd "$dir" && sha256sum manifest.txt | cut -d' ' -f1 | sed 's/$/  manifest.txt/') >"$dir/manifest.sha256"
}

stage_fetch() {
    local spec version tag release
    for spec in "${SPECS[@]}"; do
        IFS='|' read -r version tag release <<<"$spec"
        if [ $# -eq 0 ] || [[ " $* " == *" $version "* ]]; then
            fetch "https://github.com/unicode-org/cldr-json/releases/download/$version/cldr-$version-json-full.zip" "$(cldr_archive "$version")"
        fi
    done
    for spec in "${SPECS[@]}"; do
        IFS='|' read -r version tag release <<<"$spec"
        if [ $# -eq 0 ] || [[ " $* " == *" $tag "* ]]; then
            # A cached datagen binary makes the source archive unnecessary.
            [ -x "$cache_root/datagen/$tag/icu4x-datagen" ] && continue
            fetch "https://codeload.github.com/unicode-org/icu4x/tar.gz/refs/tags/icu%40$release" "$ARCHIVES/icu4x-$release.tar.gz"
        fi
    done
    local tz
    for tz in "${TZDB_SPECS[@]}"; do
        if [ $# -eq 0 ] || [[ " $* " == *" $tz "* ]]; then
            [ -f "$cache_root/tzdb/$tz/zoneinfo/UTC" ] && continue
            fetch "https://data.iana.org/time-zones/releases/tzdata$tz.tar.gz" "$ARCHIVES/tzdata$tz.tar.gz"
        fi
    done
    stamp "fetch complete"
}

stage_extract() {
    local spec version tag release
    for spec in "${SPECS[@]}"; do
        IFS='|' read -r version tag release <<<"$spec"
        if [ $# -eq 0 ] || [[ " $* " == *" $version "* ]]; then
            cldr_root "$version" >/dev/null
        fi
    done
    stamp "extract complete"
}

stage_datagen() {
    local spec version tag release
    for spec in "${SPECS[@]}"; do
        IFS='|' read -r version tag release <<<"$spec"
        if [ $# -eq 0 ] || [[ " $* " == *" $tag "* ]]; then
            datagen_binary "$tag" "$release" >/dev/null
        fi
    done
    stamp "datagen complete"
}

tzdata_root() {
    local version=$1
    local root="$cache_root/tzdb/$version"
    if [ -f "$root/zoneinfo/UTC" ] && [ -d "$root/src" ]; then
        printf '%s\n' "$root/zoneinfo"
        return
    fi
    local archive="$ARCHIVES/tzdata$version.tar.gz"
    fetch "https://data.iana.org/time-zones/releases/tzdata$version.tar.gz" "$archive"
    stamp "compiling IANA tzdata $version"
    rm -rf "$root"
    mkdir -p "$root/src" "$root/zoneinfo"
    bsdtar -xf "$archive" -C "$root/src"
    (
        cd "$root/src"
        zic -d "$root/zoneinfo" africa antarctica asia australasia europe northamerica southamerica etcetera backward
    )
    [ -f "$root/zoneinfo/UTC" ] || die "zic did not compile $version"
    printf '%s\n' "$root/zoneinfo"
}

stage_tzdb() {
    local version zoneinfo dir
    for version in "${TZDB_SPECS[@]}"; do
        if [ $# -ne 0 ] && [[ " $* " != *" $version "* ]]; then
            continue
        fi
        zoneinfo=$(tzdata_root "$version")
        dir="$data_root/tzdb/$version"
        mkdir -p "$dir"
        stamp "writing tzdb $version transitions"
        python3 "$repo_root/packaging/tzdb-zones.py" "$zoneinfo" "$version" "$dir"
        write_manifest "$dir" tzdb "$version" "" zones.txt
    done
    stamp "tzdb complete"
}

stage_blobs() {
    local spec version tag release dir root bin
    for spec in "${SPECS[@]}"; do
        IFS='|' read -r version tag release <<<"$spec"
        if [ $# -ne 0 ] && [[ " $* " != *" $version "* ]]; then
            continue
        fi
        dir="$data_root/cldr/$version"
        [ -f "$dir/locales.txt" ] || die "missing $dir/locales.txt"
        root=$(cldr_root "$version")
        bin=$(datagen_binary "$tag" "$release")
        stamp "generating CLDR $version blob with $tag"
        "$bin" --format blob --cldr-root "$root" \
            -m "${MARKERS[@]}" -l "${LOCALES[@]}" --overwrite \
            -o "$dir/blob" >&2
        [ -s "$dir/blob" ] || die "datagen produced no blob for CLDR $version"
        write_manifest "$dir" cldr "$version" "cldr-data $tag" blob locales.txt
    done

    stamp "blobs complete"
}

command=${1:-all}
if [ $# -gt 0 ]; then
    shift
fi
case "$command" in
    all)
        stage_fetch
        stage_extract
        stage_datagen
        stage_blobs
        stage_tzdb
        ;;
    fetch) stage_fetch "$@" ;;
    extract) stage_extract "$@" ;;
    datagen) stage_datagen "$@" ;;
    blobs) stage_blobs "$@" ;;
    tzdb) stage_tzdb "$@" ;;
    *) die "unknown stage $command (expected all, fetch, extract, datagen or blobs)" ;;
esac

stamp "done (${command}) in $(( $(date +%s) - START ))s"
