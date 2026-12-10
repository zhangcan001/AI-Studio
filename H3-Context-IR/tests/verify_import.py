"""Assert frozen prompt, ordered media and queue state in the owned Native DB."""

import hashlib
import json
import sqlite3
import sys
from pathlib import Path

database, package, batch_id = sys.argv[1:]
manifest = json.loads((Path(package) / "manifest.json").read_text(encoding="utf-8"))
connection = sqlite3.connect(Path(database).resolve().as_uri() + "?mode=ro", uri=True)
status, = connection.execute("SELECT status FROM production_batches WHERE id = ?", (batch_id,)).fetchone()
assert status == "READY"
items = connection.execute("""
    SELECT status, task_id, workflow_version_id, recipe_id, values_json
    FROM production_batch_items WHERE batch_id = ? ORDER BY ordinal
""", (batch_id,)).fetchall()
assert len(items) == len(manifest["shots"])


def verify_media(asset, relative_path):
    name, digest, path, root = connection.execute("""
        SELECT a.original_name, a.sha256, a.storage_path, p.root_path FROM assets a
        JOIN projects p ON p.id = a.project_id WHERE a.id = ?
    """, (asset,)).fetchone()
    stored = Path(root) / path
    with stored.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    assert name == Path(relative_path).name and actual == digest == Path(relative_path).stem


verified = []
for shot, (status, task, workflow, recipe, raw) in zip(manifest["shots"], items, strict=True):
    fields = json.loads(raw)
    pin = shot["generator"] if "generator" in shot else manifest["generators"][shot["mode"]]
    assert status == "PENDING" and task is None
    assert (workflow, recipe) == (pin["workflowVersionId"], pin["recipeId"])
    assert fields["prompt"]["value"] == shot["prompt"], shot["id"]
    assert fields["duration_seconds"]["value"] == shot["durationSeconds"]
    for key, wire in (("first_frame", "firstFrame"), ("last_frame", "lastFrame")):
        if wire in shot:
            verify_media(fields[key]["assetId"], shot[wire])
    for key, wire in (("reference_images", "references"), ("reference_videos", "referenceVideos"),
                      ("reference_audios", "referenceAudios")):
        if shot.get(wire):
            for asset, path in zip(fields[key]["assetIds"], shot[wire], strict=True):
                verify_media(asset, path)
    verified.append({"case": shot["id"], "mode": shot["mode"], "frozen_prompt_and_media": "PASS"})
tasks, = connection.execute("SELECT COUNT(*) FROM tasks").fetchone()
assert tasks == 0
entities, = connection.execute("SELECT COUNT(*) FROM story_entities").fetchone()
bindings, = connection.execute("SELECT COUNT(*) FROM shot_story_entity_bindings").fetchone()
print(json.dumps({"queue_status": "READY", "tasks": tasks, "entities": entities,
                  "entity_bindings": bindings, "items": verified}))
