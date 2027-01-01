#!/usr/bin/env bash
# Verifies the formal Arch package set: identity, metadata consistency,
# dependency split, Cargo directory source contents and signature material.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PKGBUILD="$ROOT/packaging/PKGBUILD"
SELF_TEST=0
if [[ "${1:-}" == "--self-test" ]]; then
    SELF_TEST=1
    shift
fi
DIR=$(cd "${1:?usage: verify-packages.sh [--self-test] <dir>}" && pwd)

PKGVER=$(sed -n 's/^pkgver=//p' "$PKGBUILD")
PKGREL=$(sed -n 's/^pkgrel=//p' "$PKGBUILD")
ARCH=$(uname -m)
REQUIRE=${LUWE_SDK_REQUIRE_SIGNATURES:-0}
VERIFY_KEY=${LUWE_SDK_VERIFY_KEY:-}
GPG_HOME=""
if [[ -n "$VERIFY_KEY" ]]; then
    # gpg 2.4 ignores --keyring for verification while keyboxd is enabled, so
    # verify inside an isolated home that only holds the provided public key.
    GPG_HOME=$(mktemp -d)
    trap 'rm -rf "$GPG_HOME"' EXIT
    chmod 700 "$GPG_HOME"
    if ! GNUPGHOME="$GPG_HOME" gpg --batch --import "$VERIFY_KEY" >/dev/null 2>&1; then
        echo "cannot import verification key: $VERIFY_KEY" >&2
        exit 1
    fi
fi

verify() {
    local dir="$1"
    if ! (cd "$dir" && sha256sum --check --strict --quiet SHA256SUMS); then
        return 1
    fi
    if ! python3 - "$dir" "$PKGVER" "$PKGREL" "$ARCH" "$ROOT" "$REQUIRE" <<'PY'
import os
import subprocess
import sys
import tomllib

directory, pkgver, pkgrel, arch, root, require = sys.argv[1:7]
package_version = f"{pkgver}-{pkgrel}"
packages = {
    "luwe-sdk-cargo-source",
    "luwe-sdk-locale-runtime",
    "luwe-sdk-locale-dev",
    "luwe-sdk-controls-runtime",
    "luwe-sdk-controls-dev",
    "luwe-sdk-runtime",
    "luwe-sdk-dev",
}
problems = []


def fail(message):
    problems.append(message)


def package_path(name):
    path = os.path.join(directory, f"{name}-{package_version}-{arch}.pkg.tar.zst")
    if not os.path.exists(path):
        fail(f"missing package {os.path.basename(path)}")
    return path


def pkginfo(path):
    output = subprocess.check_output(["bsdtar", "-xOf", path, ".PKGINFO"], text=True)
    values = {}
    for line in output.splitlines():
        if " = " in line and not line.startswith(" "):
            key, value = line.split(" = ", 1)
            values.setdefault(key, []).append(value)
    return values


def package_files(path):
    output = subprocess.check_output(["bsdtar", "-tf", path], text=True)
    return [line.strip().rstrip("/") for line in output.splitlines() if line.strip()]


def package_text(path, member):
    try:
        return subprocess.check_output(["bsdtar", "-xOf", path, member], text=True)
    except subprocess.CalledProcessError:
        fail(f"{os.path.basename(path)} misses {member}")
        return ""


def metadata(path, name):
    text = package_text(path, f"usr/share/luwe-sdk/metadata/{name}.toml")
    return tomllib.loads(text) if text else {}


def crate_version(crate):
    path = os.path.join(root, "crates", crate, "Cargo.toml")
    return tomllib.load(open(path, "rb"))["package"]["version"]


def crate_rust_version(crate):
    path = os.path.join(root, "crates", crate, "Cargo.toml")
    return str(tomllib.load(open(path, "rb"))["package"]["rust-version"])


def declared(path, key):
    import re
    for value in pkginfo(path).get("depend", []):
        match = re.fullmatch(r"([A-Za-z0-9@._+-]+)(>=|<=|=|>|<)?(.*)", value)
        if match and match.group(1) == key:
            return (match.group(2) or "") + match.group(3)
    return None


installed = sorted(name for name in os.listdir(directory) if name.endswith(".pkg.tar.zst"))
if len(installed) != len(packages):
    fail(f"expected {len(packages)} packages, found {len(installed)}")
sums = open(os.path.join(directory, "SHA256SUMS")).read().split("\n")
summed = {line.split()[1] for line in sums if line.strip()}
if summed != set(installed):
    fail("SHA256SUMS does not cover exactly the built packages")

for name in packages:
    info = pkginfo(package_path(name))
    if info.get("pkgname") != [name]:
        fail(f"{name} declares pkgname {info.get('pkgname')}")
    if info.get("pkgver") != [package_version]:
        fail(f"{name} declares pkgver {info.get('pkgver')} instead of {package_version}")
    if info.get("arch") != [arch]:
        fail(f"{name} declares arch {info.get('arch')} instead of {arch}")

cargo_source = package_path("luwe-sdk-cargo-source")
source_files = package_files(cargo_source)
for crate in ("luwe-sdk-locale", "luwe-sdk-controls", "luwe-sdk"):
    crate_dir = f"usr/share/luwe-sdk/cargo/vendor/{crate}-{crate_version(crate)}"
    if crate_dir not in source_files:
        fail(f"cargo source misses {crate_dir}")
    elif f"{crate_dir}/.cargo-checksum.json" not in source_files:
        fail(f"{crate_dir} has no .cargo-checksum.json")
if "usr/share/luwe-sdk/cargo/config.toml" not in source_files:
    fail("cargo source misses the source replacement template")
else:
    template = package_text(cargo_source, "usr/share/luwe-sdk/cargo/config.toml")
    if 'directory = "/usr/share/luwe-sdk/cargo/vendor"' not in template:
        fail("cargo source template does not point at the fixed vendor directory")

locale_runtime = package_path("luwe-sdk-locale-runtime")
locale_meta = metadata(locale_runtime, "luwe-sdk-locale")
expected = {
    "crate": "luwe-sdk-locale",
    "version": crate_version("luwe-sdk-locale"),
    "api_version": crate_version("luwe-sdk-locale"),
    "mf2_syntax_version": "MF2 2.0",
}
for key, value in expected.items():
    if locale_meta.get(key) != value:
        fail(f"locale metadata {key} is {locale_meta.get(key)!r}, expected {value!r}")
cldr_versions = sorted(os.listdir(os.path.join(root, "data", "cldr")))
tzdb_versions = sorted(os.listdir(os.path.join(root, "data", "tzdb")))
for key, value in (("cldr_versions", cldr_versions), ("tzdb_versions", tzdb_versions)):
    if sorted(locale_meta.get(key) or []) != value:
        fail(f"locale metadata {key} is {locale_meta.get(key)!r}, expected {value!r}")
if pkginfo(locale_runtime).get("depend") != ["glibc"]:
    fail(f"locale runtime must depend on glibc only, got {pkginfo(locale_runtime).get('depend')}")
for package in ("luwe-sdk-locale-runtime", "luwe-sdk-locale-dev"):
    if any("luwe-sdk-controls" in dep for dep in pkginfo(package_path(package)).get("depend", [])):
        fail(f"{package} must not depend on the controls library")

locale_files = package_files(locale_runtime)
for version in cldr_versions:
    base = f"usr/share/luwe-sdk/data/cldr/{version}"
    for member in ("manifest.txt", "manifest.sha256", "locales.txt", "blob"):
        if f"{base}/{member}" not in locale_files:
            fail(f"CLDR {version} misses {member}")
for version in tzdb_versions:
    base = f"usr/share/luwe-sdk/data/tzdb/{version}"
    for member in ("manifest.txt", "manifest.sha256"):
        if f"{base}/{member}" not in locale_files:
            fail(f"tzdb {version} misses {member}")

if "gtk" in " ".join(pkginfo(locale_runtime).get("depend", [])).lower():
    fail("locale runtime must not depend on GTK")
if "gtk" in " ".join(pkginfo(package_path("luwe-sdk-locale-dev")).get("depend", [])).lower():
    fail("locale dev package must not depend on GTK")

controls_runtime = package_path("luwe-sdk-controls-runtime")
controls_meta = metadata(controls_runtime, "luwe-sdk-controls")
for key, value in (
    ("crate", "luwe-sdk-controls"),
    ("version", crate_version("luwe-sdk-controls")),
    ("api_version", crate_version("luwe-sdk-controls")),
    ("mf2_syntax_version", "MF2 2.0"),
):
    if controls_meta.get(key) != value:
        fail(f"controls metadata {key} is {controls_meta.get(key)!r}, expected {value!r}")

pkgbuild = open(os.path.join(root, "packaging", "PKGBUILD"), encoding="utf-8").read()
def pkgbuild_value(key):
    import re
    match = re.search(rf"^{key}=(.+)$", pkgbuild, re.MULTILINE)
    return match.group(1).strip() if match else None

gtk_min = pkgbuild_value("_gtk4_min")
rust_min = pkgbuild_value("_rust_min")
if controls_meta.get("minimum_gtk_version") != gtk_min:
    fail(f"controls metadata minimum_gtk_version is {controls_meta.get('minimum_gtk_version')!r}, expected {gtk_min!r}")
if controls_meta.get("minimum_rust_version") != rust_min:
    fail(f"controls metadata minimum_rust_version is {controls_meta.get('minimum_rust_version')!r}, expected {rust_min!r}")
if crate_rust_version("luwe-sdk-locale") != rust_min:
    fail("crate rust-version differs from the PKGBUILD _rust_min")
if declared(controls_runtime, "gtk4") != f">={gtk_min}":
    fail(f"controls runtime does not declare gtk4>={gtk_min}")
if declared(package_path("luwe-sdk-controls-dev"), "gtk4") != f">={gtk_min}":
    fail(f"controls dev package does not declare gtk4>={gtk_min}")

sdk_runtime = package_path("luwe-sdk-runtime")
sdk_meta = metadata(sdk_runtime, "luwe-sdk")
for key, value in (
    ("crate", "luwe-sdk"),
    ("version", crate_version("luwe-sdk")),
    ("api_version", crate_version("luwe-sdk")),
    ("mf2_syntax_version", "MF2 2.0"),
    ("minimum_gtk_version", gtk_min),
    ("minimum_rust_version", rust_min),
    ("ui_runtime_migration_major", crate_version("luwe-sdk")),
):
    if sdk_meta.get(key) != value:
        fail(f"sdk metadata {key} is {sdk_meta.get(key)!r}, expected {value!r}")
migrations = sdk_meta.get("ui_runtime_migration") or []
expected_consumers = {"sdk-foundation", "settings", "files", "shell", "terminal"}
actual_consumers = {entry.get("consumer") for entry in migrations}
if actual_consumers != expected_consumers:
    fail(f"sdk migration table consumers are {sorted(actual_consumers)}, expected {sorted(expected_consumers)}")
for entry in migrations:
    if not entry.get("old_api") or not entry.get("new_api") or not entry.get("evidence"):
        fail(f"sdk migration row for {entry.get('consumer')} is incomplete")
if declared(sdk_runtime, "gtk4") != f">={gtk_min}":
    fail(f"sdk runtime does not declare gtk4>={gtk_min}")
if declared(package_path("luwe-sdk-dev"), "gtk4") != f">={gtk_min}":
    fail(f"sdk dev package does not declare gtk4>={gtk_min}")

controls_dev = package_path("luwe-sdk-controls-dev")
controls_files = package_files(controls_dev)
vendor_prefix = "usr/share/luwe-sdk/cargo/vendor/"
gtk_crates = set()
for entry in controls_files:
    if not entry.startswith(vendor_prefix):
        continue
    parts = entry[len(vendor_prefix):].split("/")
    if len(parts) >= 2:
        gtk_crates.add(parts[0])
if not any(name.startswith(("gtk4-", "glib-", "gdk4-")) for name in gtk_crates):
    fail("controls dev package does not vendor its GTK build dependencies")
for crate in gtk_crates:
    if f"{vendor_prefix}{crate}/.cargo-checksum.json" not in controls_files:
        fail(f"vendored crate {crate} is missing .cargo-checksum.json")

summary = f"package check ok: {len(packages)} packages for {arch} {package_version}"
if problems:
    for problem in problems:
        print(f"package check failed: {problem}", file=sys.stderr)
    sys.exit(1)
print(summary)
PY
    then
        return 1
    fi

    local package
    for package in "$dir"/luwe-sdk-*.pkg.tar.zst; do
        if [[ -f "$package.sig" ]]; then
            [[ -n "$VERIFY_KEY" ]] || {
                echo "signature exists but LUWE_SDK_VERIFY_KEY is not set" >&2
                return 1
            }
            GNUPGHOME="$GPG_HOME" gpg --batch --verify "$package.sig" "$package" >/dev/null 2>&1 || {
                echo "invalid signature: $(basename "$package")" >&2
                return 1
            }
            echo "signature ok: $(basename "$package")"
        elif [[ "$REQUIRE" == "1" ]]; then
            echo "missing required signature: $(basename "$package")" >&2
            return 1
        fi
    done
    if [[ "$REQUIRE" == "1" ]]; then
        [[ -f "$dir/luwe-sdk.db.tar.gz.sig" ]] || {
            echo "missing required repository database signature" >&2
            return 1
        }
        [[ -n "$VERIFY_KEY" ]] || {
            echo "repository signature exists but LUWE_SDK_VERIFY_KEY is not set" >&2
            return 1
        }
        GNUPGHOME="$GPG_HOME" gpg --batch --verify "$dir/luwe-sdk.db.tar.gz.sig" "$dir/luwe-sdk.db.tar.gz" >/dev/null 2>&1 || {
            echo "invalid repository database signature" >&2
            return 1
        }
    fi
}

verify "$DIR"

if (( SELF_TEST )); then
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp" "$GPG_HOME" "${work:-}"' EXIT
    cp -a "$DIR"/. "$tmp/"
    rm -f "$tmp"/*.sig
    tamper_metadata() {
        local prefix=$1 member=$2 expression=$3 expected=$4
        work=$(mktemp -d)
        local package="$tmp/$(basename "$prefix")-${PKGVER}-${PKGREL}-${ARCH}.pkg.tar.zst"
        rm -f "$package.sig"
        bsdtar -xf "$package" -C "$work"
        sed -i "$expression" "$work/usr/share/luwe-sdk/metadata/$member"
        rm -f "$package"
        (cd "$work" && bsdtar -cf - .PKGINFO .MTREE usr | zstd -q -c > "$package")
        (cd "$tmp" && sha256sum luwe-sdk-*.pkg.tar.zst > SHA256SUMS)
        if (LUWE_SDK_REQUIRE_SIGNATURES=0 verify "$tmp" >"$tmp/out.log" 2>&1); then
            echo "self-test failed: a mismatched metadata version was accepted" >&2
            exit 1
        fi
        if ! grep -q "$expected" "$tmp/out.log"; then
            echo "self-test failed for an unexpected reason:" >&2
            cat "$tmp/out.log" >&2
            exit 1
        fi
        rm -rf "$work"
        # Restore the untouched artifacts before the next tamper.
        cp -a "$DIR"/. "$tmp/"
        rm -f "$tmp"/*.sig
        work=""
    }
    tamper_metadata luwe-sdk-locale-runtime luwe-sdk-locale.toml \
        's/^version = .*/version = "9.9.9"/' \
        "locale metadata version"
    tamper_metadata luwe-sdk-runtime luwe-sdk.toml \
        's/^ui_runtime_migration_major = .*/ui_runtime_migration_major = "0.1.0"/' \
        "sdk metadata ui_runtime_migration_major"
    echo "package check self-test ok: mismatched metadata is rejected"
fi
