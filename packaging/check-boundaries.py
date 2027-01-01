#!/usr/bin/env python3
"""Boundary scans for C-76: no backend crates or types in SDK public API or consumers.

Modes:
  sdk-api                     Scan the luwe-sdk facade public API and generated docs.
  consumer PATH               Scan one application repository (source, manifests, direct deps).
  all                         SDK API scan plus every consumer given by LUWE_SDK_CONSUMERS.
  --self-test                 Exercise a clean and a violating consumer scan.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
import tempfile
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SDK_SRC = os.path.join(ROOT, "crates", "luwe-sdk", "src")
SDK_DOCS = os.path.join(ROOT, "target", "doc", "luwe-sdk")
BACKEND_CRATES = (
    "gtk4", "gtk", "gdk4", "gdk", "gsk4", "gsk", "glib", "gio", "gobject",
    "pango", "pangocairo", "cairo", "graphene", "atk", "gdk-pixbuf",
)
# GTK usage is legal only in the SDK-private adapter and in test conformance code.
BACKEND_ALLOWED_FILES = {"gtk_adapter.rs", "conformance.rs"}
TEXT_SUFFIXES = {".rs"}
SKIP_DIRS = {"target", ".git", "vendor", "examples"}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")


def violations_in_text(text: str, filename: str) -> list[str]:
    found = []
    for token in BACKEND_CRATES:
        if re.search(r"(?<![A-Za-z0-9_-])" + re.escape(token) + r"(?![A-Za-z0-9_-])", text):
            found.append(f"{filename}: backend crate reference `{token}`")
    return found


def scan_sdk_api() -> list[str]:
    found: list[str] = []
    lib_path = os.path.join(SDK_SRC, "lib.rs")
    for root, _, files in os.walk(SDK_SRC):
        for name in files:
            if not name.endswith(".rs") or name in BACKEND_ALLOWED_FILES:
                continue
            path = os.path.join(root, name)
            found.extend(violations_in_text(open(path, encoding="utf-8").read(), os.path.relpath(path, ROOT)))
    public_api = open(lib_path, encoding="utf-8").read()
    for use_line in re.findall(r"pub use[^;]*;", public_api):
        found.extend(violations_in_text(use_line, "crates/luwe-sdk/src/lib.rs"))
    for root, _, files in os.walk(SDK_SRC):
        for name in files:
            if name in BACKEND_ALLOWED_FILES:
                continue
            path = os.path.join(root, name)
            if re.search(r"\bpub fn widget\b", open(path, encoding="utf-8").read()):
                found.append(
                    f"{os.path.relpath(path, ROOT)}: app-callable widget() entry point (C-38)"
                )
    if os.path.isdir(SDK_DOCS):
        for root, _, files in os.walk(SDK_DOCS):
            for name in files:
                if name.endswith(".html") or name.endswith(".js"):
                    path = os.path.join(root, name)
                    found.extend(violations_in_text(open(path, encoding="utf-8").read(), os.path.relpath(path, ROOT)))
    return found


def scan_consumer(path: str) -> list[str]:
    found: list[str] = []
    if not os.path.isdir(path):
        return [f"{path}: consumer directory does not exist"]
    manifests = []
    locks = []
    for root, dirs, files in os.walk(path):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        for name in files:
            full = os.path.join(root, name)
            if name.endswith(tuple(TEXT_SUFFIXES)):
                found.extend(
                    violations_in_text(open(full, encoding="utf-8").read(), os.path.relpath(full, path))
                )
            elif name == "Cargo.toml":
                manifests.append(full)
            elif name == "Cargo.lock":
                locks.append(full)
    for manifest in manifests:
        found.extend(scan_manifest(manifest, path))
    for lock in locks:
        found.extend(scan_lock_graph(lock, path))
    return found


def dependency_tables(document: dict) -> list[dict]:
    tables = []
    for section in (document, document.get("workspace", {})):
        for key in DEPENDENCY_TABLES:
            if isinstance(section.get(key), dict):
                tables.append(section[key])
    for target in (document.get("target") or {}).values():
        if isinstance(target, dict):
            for key in DEPENDENCY_TABLES:
                if isinstance(target.get(key), dict):
                    tables.append(target[key])
    return tables


def scan_manifest(manifest: str, consumer: str) -> list[str]:
    found = []
    relative = os.path.relpath(manifest, consumer)
    try:
        document = tomllib.load(open(manifest, "rb"))
    except tomllib.TOMLDecodeError as error:
        return [f"{relative}: cannot parse manifest: {error}"]
    for table in dependency_tables(document):
        for name, spec in table.items():
            if name in BACKEND_CRATES or name.split("-")[0] in BACKEND_CRATES:
                found.append(f"{relative}: direct dependency `{name}` is a backend crate")
            if isinstance(spec, dict):
                package = spec.get("package")
                if isinstance(package, str) and package in BACKEND_CRATES:
                    found.append(f"{relative}: renamed direct dependency on `{package}`")
                for feature in spec.get("features") or []:
                    if any(token in feature.lower() for token in BACKEND_CRATES):
                        found.append(f"{relative}: feature `{feature}` selects a backend crate")
    for feature, values in (document.get("features") or {}).items():
        for value in values or []:
            if any(token in value.lower() for token in BACKEND_CRATES):
                found.append(f"{relative}: feature `{feature}` exposes `{value}`")
    return found


def scan_lock_graph(lock: str, consumer: str) -> list[str]:
    found = []
    relative = os.path.relpath(lock, consumer)
    try:
        document = tomllib.load(open(lock, "rb"))
    except tomllib.TOMLDecodeError as error:
        return [f"{relative}: cannot parse lockfile: {error}"]
    packages = document.get("package") or []
    adjacency: dict[str, set[str]] = {}
    depended: set[str] = set()
    for package in packages:
        deps = adjacency.setdefault(package["name"], set())
        for dependency in package.get("dependencies") or []:
            name = dependency.split()[0]
            deps.add(name)
            depended.add(name)
    roots = [name for name in adjacency if name not in depended]
    visited: set[str] = set()
    stack = list(roots)
    while stack:
        name = stack.pop()
        if name in visited:
            continue
        visited.add(name)
        if name == "luwe-sdk":
            # Dependencies of the facade are allowed to be graphics crates.
            continue
        if name in BACKEND_CRATES:
            found.append(f"{relative}: backend crate `{name}` is reachable without the luwe-sdk facade")
        stack.extend(adjacency.get(name, ()))
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mode", nargs="?", choices=["sdk-api", "consumer", "all"])
    parser.add_argument("path", nargs="?")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()

    if args.self_test:
        with tempfile.TemporaryDirectory(prefix="luwe-sdk-boundaries-") as work:
            clean = os.path.join(work, "clean")
            dirty = os.path.join(work, "dirty")
            for directory in (clean, dirty):
                os.makedirs(os.path.join(directory, "src"))
            open(os.path.join(clean, "Cargo.toml"), "w").write(
                '[package]\nname = "clean"\n'
            )
            open(os.path.join(dirty, "Cargo.toml"), "w").write(
                '[package]\nname = "dirty"\n\n[dependencies]\ngtk4 = "0.10"\n'
            )
            open(os.path.join(clean, "Cargo.lock"), "w").write(
                'version = 3\n\n[[package]]\nname = "clean"\ndependencies = ["luwe-sdk"]\n\n'
                '[[package]]\nname = "luwe-sdk"\ndependencies = ["gtk4"]\n\n'
                '[[package]]\nname = "gtk4"\n'
            )
            open(os.path.join(dirty, "Cargo.lock"), "w").write(
                'version = 3\n\n[[package]]\nname = "dirty"\ndependencies = ["gtk4"]\n\n'
                '[[package]]\nname = "gtk4"\n'
            )
            if scan_consumer(clean) or not scan_consumer(dirty):
                print("boundary self-test failed")
                return 1
        print("boundary self-test ok")
        return 0

    if not args.mode:
        parser.error("mode is required unless --self-test is used")
    found: list[str] = []
    if args.mode in {"sdk-api", "all"}:
        found.extend(scan_sdk_api())
    if args.mode == "consumer":
        found.extend(scan_consumer(args.path or ""))
    if args.mode == "all":
        consumers = os.environ.get("LUWE_SDK_CONSUMERS", "")
        if not consumers:
            print("LUWE_SDK_CONSUMERS is not set; scanning the SDK API only")
        for consumer in consumers.splitlines():
            found.extend(scan_consumer(consumer.strip()))

    for item in found:
        print(item)
    if found:
        print(f"boundary scan failed: {len(found)} violation(s)")
        return 1
    print("boundary scan passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
