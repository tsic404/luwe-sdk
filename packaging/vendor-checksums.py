#!/usr/bin/env python3
"""Writes the .cargo-checksum.json recorded by Cargo directory sources."""
import hashlib
import json
import os
import sys

target = sys.argv[1]
files = {}
for directory, _, names in os.walk(target):
    for name in names:
        if name == ".cargo-checksum.json":
            continue
        path = os.path.join(directory, name)
        relative = os.path.relpath(path, target).replace(os.sep, "/")
        with open(path, "rb") as handle:
            files[relative] = hashlib.sha256(handle.read()).hexdigest()
with open(os.path.join(target, ".cargo-checksum.json"), "w", encoding="utf-8") as handle:
    json.dump({"files": files, "package": None}, handle)
