"""Perform a local structural and media check of an AI Studio folder-batch manifest."""

import argparse
import json
import subprocess
from pathlib import Path, PureWindowsPath

from director import EXTENSIONS, load, media_info, require, schema_check


def check(root):
    root = root.resolve(strict=True)
    manifest_path = root / "manifest.json"
    require(manifest_path.stat().st_size <= 1024 * 1024, "Manifest exceeds 1 MiB")
    manifest = load(manifest_path)
    schema_check("AI_STUDIO_IMPORT_SCHEMA.json", manifest)
    defaults = manifest.get("defaults", {})
    shots = manifest["shots"]
    require(not manifest.get("queue", {}).get("create", True) or len(shots) <= 100,
            "Queue preparation accepts at most 100 selected shots")
    files = set()
    ids = set()
    for row in shots:
        label = row.get("id")
        if label:
            require(label.strip() and label not in ids, "Empty or duplicate shot ID")
            ids.add(label)
        mode = row.get("mode", defaults.get("mode"))
        require(mode in manifest["generators"], f"Missing declared mode or generator: {label}")
        prompt = row.get("prompt", row.get("description", ""))
        require(prompt.strip(), f"Empty prompt: {label}")
        frames = {key for key in ("firstFrame", "lastFrame") if key in row}
        expected = {"image": {"firstFrame"}, "firstLast": {"firstFrame", "lastFrame"}}.get(mode, set())
        require(frames == expected, f"Frame slots do not match {mode}: {label}")
        if mode == "reference":
            mention_text = " ".join([prompt, *(row.get(field, "") for field in ("style", "summary", "soundscape", "music"))])
            require(row.get("references") or "@" in mention_text, f"Reference mode needs an image or entity mention: {label}")
        else:
            require(not (row.get("references") or row.get("characters") or "@" in prompt), f"Unexpected reference: {label}")
        files.update(row[key] for key in frames)
        files.update(row.get("references", []))
    for entity in manifest.get("characters", []):
        files.update(entity["images"])
        require(entity.get("cover", entity["images"][0]) in entity["images"], f"Entity cover is not declared: {entity['name']}")
    for relative in files:
        path = (root / Path(*PureWindowsPath(relative).parts)).resolve(strict=True)
        require(path.is_relative_to(root) and path.is_file() and path.suffix.lower() in EXTENSIONS["image"],
                f"Invalid package image: {relative}")
        media_info(path, "image")
    return {"structure_and_media": "PASS", "rows": len(shots), "files": len(files),
            "target_catalog_and_import": "NOT_RUN"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(check(args.folder)))
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f"AI Studio package check failed: {error}\n")
