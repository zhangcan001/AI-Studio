"""Perform a local structural and media check of an AI Studio folder-batch manifest."""

import argparse
import json
import subprocess
from pathlib import Path, PureWindowsPath

from director import EXTENSIONS, IMPORT_LIMIT, MEDIA_FIELDS, load, media_info, require, schema_check


def check(root):
    root = root.resolve(strict=True)
    manifest_path = root / "manifest.json"
    require(manifest_path.stat().st_size <= IMPORT_LIMIT, "Manifest exceeds 16 MiB")
    manifest = load(manifest_path)
    schema_check("AI_STUDIO_IMPORT_SCHEMA.json", manifest)
    defaults = manifest.get("defaults", {})
    shots = manifest["shots"]
    require(not manifest.get("queue", {}).get("create", True) or len(shots) <= 100,
            "Queue preparation accepts at most 100 selected shots")
    files = {"image": set(), "audio": set(), "video": set()}
    durations = {}
    ids = set()
    for row in shots:
        label = row.get("id")
        if label:
            require(label.strip() and label not in ids, "Empty or duplicate shot ID")
            ids.add(label)
        mode = row.get("mode", defaults.get("mode"))
        require(mode and (row.get("generator") or mode in manifest["generators"]), f"Missing declared mode or generator: {label}")
        prompt = row.get("prompt", row.get("description", ""))
        require(prompt.strip(), f"Empty prompt: {label}")
        frames = {key for key in ("firstFrame", "lastFrame") if key in row}
        expected = {"image": {"firstFrame"}, "firstLast": {"firstFrame", "lastFrame"}}.get(mode, set())
        require(frames == expected, f"Frame slots do not match {mode}: {label}")
        if mode == "reference":
            mention_text = " ".join([prompt, *(row.get(field, "") for field in ("style", "summary", "soundscape", "music"))])
            require(row.get("references") or row.get("referenceVideos") or "@" in mention_text,
                    f"Reference mode needs an image, video or entity mention: {label}")
            require(sum(len(row.get(field, [])) for field in MEDIA_FIELDS.values()) <= 12
                    and len(row.get("references", [])) <= 9, f"Too many references: {label}")
        else:
            require(not (any(row.get(key) for key in MEDIA_FIELDS.values()) or row.get("characters") or "@" in prompt),
                    f"Unexpected reference: {label}")
        files["image"].update(row[key] for key in frames)
        for kind, field in MEDIA_FIELDS.items():
            files[kind].update(row.get(field, []))
    for entity in manifest.get("characters", []):
        files["image"].update(entity["images"])
        require(entity.get("cover", entity["images"][0]) in entity["images"], f"Entity cover is not declared: {entity['name']}")
    for kind, paths in files.items():
        for relative in paths:
            path = (root / Path(*PureWindowsPath(relative).parts)).resolve(strict=True)
            require(path.is_relative_to(root) and path.is_file() and path.suffix.lower() in EXTENSIONS[kind]
                    and path.suffix.lower() != ".opus", f"Invalid package {kind}: {relative}")
            durations[relative] = media_info(path, kind)
    for row in shots:
        for field in ("referenceVideos", "referenceAudios"):
            require(sum(durations[path] for path in row.get(field, [])) <= 15, f"{field} exceeds 15 seconds")
    return {"structure_and_media": "PASS", "rows": len(shots), "files": sum(map(len, files.values())),
            "target_catalog_and_import": "NOT_RUN"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(check(args.folder)))
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f"AI Studio package check failed: {error}\n")
