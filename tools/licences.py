#!/usr/bin/env python3
"""Writes crates/app/assets/licences.txt: the open source software inside the
app, who made it and under which licences. Run it after changing dependencies:

    python3 tools/licences.py
"""

import collections
import json
import os
import re
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates/app/assets/licences.txt")
PLATFORMS = ["aarch64-linux-android", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
# The first of these that a package offers is the one it is used under.
ORDER = ["MIT", "Apache-2.0", "BSD-3-Clause", "BSD-2-Clause", "ISC", "Zlib", "BSL-1.0", "Unicode-3.0", "MPL-2.0", "OFL-1.1", "Ubuntu-font-1.0"]
NAMES = {
    "MIT": "MIT licence",
    "Apache-2.0": "Apache licence 2.0",
    "BSD-3-Clause": "BSD licence (3 clauses)",
    "BSD-2-Clause": "BSD licence (2 clauses)",
    "ISC": "ISC licence",
    "Zlib": "zlib licence",
    "BSL-1.0": "Boost licence",
    "Unicode-3.0": "Unicode licence 3",
    "MPL-2.0": "Mozilla licence 2.0",
}
MARKS = {
    "MIT": "Permission is hereby granted, free of charge, to any person obtaining",
    "Apache-2.0": "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION",
    "BSD-3-Clause": "Redistribution and use in source and binary forms",
    "BSD-2-Clause": "Redistribution and use in source and binary forms",
    "ISC": "Permission to use, copy, modify, and/or distribute this software",
    "Zlib": "This software is provided 'as-is'",
    "BSL-1.0": "Boost Software License - Version 1.0",
    "Unicode-3.0": "UNICODE LICENSE V3",
    "MPL-2.0": "Mozilla Public License Version 2.0",
}


def packages():
    found = {}
    for platform in PLATFORMS:
        out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--filter-platform", platform], cwd=ROOT, capture_output=True, text=True, check=True).stdout
        meta = json.loads(out)
        by_id = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo, done = [p["id"] for p in meta["packages"] if p["name"] == "editor-app"], set()
        while todo:
            i = todo.pop()
            if i in done:
                continue
            done.add(i)
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
        found.update({i: by_id[i] for i in done if by_id[i]["source"]})
    return sorted(found.values(), key=lambda p: (p["name"].lower(), p["version"]))


def licences(expression):
    """What has to be kept to: all parts joined by AND, one of those by OR."""
    kept = []
    for part in re.sub(r"[()]", "", expression.replace("/", " OR ")).split(" AND "):
        choices = [c.strip() for c in part.split(" OR ")]
        known = [o for o in ORDER if o in choices]
        if not known:
            raise SystemExit(f"unknown licence: {expression}")
        kept.append(known[0])
    return kept


def files(package):
    folder = os.path.dirname(package["manifest_path"])
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if re.match(r"(?i)(licen[sc]e|copying|notice|unlicense)", name) and os.path.isfile(path):
            yield open(path, errors="replace").read()


def paragraphs(text):
    """Joins the lines of each paragraph: the app breaks them to fit."""
    blocks = [" ".join(line.strip() for line in b.splitlines()) for b in re.split(r"\n\s*\n", text.strip())]
    return "\n\n".join(re.sub(r"  +", " ", b) for b in blocks if b.strip("-= "))


# What is inside the app and is no package.
OTHERS = ["Whisper base, the model that recognises speech (MIT licence)\nCopyright (c) 2022 OpenAI", "MediaPipe Selfie Segmentation, the model that finds people (Apache licence 2.0)\nCopyright 2021 Google LLC"]


def main():
    lines, texts, used = [], {}, collections.Counter()
    for p in packages():
        kept = licences(p["license"])
        used.update(kept)
        found = list(files(p))
        owners = []
        for text in found:
            for line in text.splitlines():
                line = line.strip(" *#/\t")
                if re.match(r"(?i)copyright (\(c\)|©|[12]\d{3})", line) and not re.search(r"\[|yyyy|name of", line) and line not in owners:
                    owners.append(line.rstrip("."))
            for k in kept:
                if k in MARKS and MARKS[k] in text and (k not in texts or len(text) < len(texts[k])) and (k != "MPL-2.0" or len(text) > 9000):
                    texts[k] = text
        if not owners:
            who = [re.sub(r"\s*<.*?>", "", a) for a in p["authors"]] or [f"the {p['name']} authors"]
            owners = ["Copyright " + ", ".join(who[:4])]
        names = " and ".join(NAMES.get(k, k) for k in kept)
        lines.append(f"{p['name']} {p['version']} ({names})\n" + "; ".join(owners[:5]))
    lines += OTHERS
    out = ["== Software\n" + "\n\n".join(lines)]
    for k in ORDER:
        if not used[k] or k not in MARKS:
            continue
        text = texts[k]
        if k == "Apache-2.0":
            text = text.split("APPENDIX:")[0]
        if k in ("MIT", "Zlib", "ISC", "BSD-2-Clause", "BSD-3-Clause"):
            # Who it belongs to is told in the list.
            text = text[text.index(MARKS[k]):]
        out.append(f"== {NAMES[k]}\n{paragraphs(text)}")
    text = "\n\n".join(out) + "\n"
    with open(OUT, "w") as f:
        f.write(text)
    print(f"{len(lines)} packages, {len(text) // 1024} kB: {dict(used)}")


if __name__ == "__main__":
    main()
