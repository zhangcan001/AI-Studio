"""Validate authored H3 Context-IR, compile prompts and publish AI Studio folders."""

import argparse
import hashlib
import json
import re
import shutil
import sqlite3
import subprocess
import tempfile
from collections import Counter
from pathlib import Path, PureWindowsPath

from jsonschema import Draft202012Validator

from profile import DIALOGUE, FIRST_LAST_PACKAGES, REFERENCE_PACKAGES, VEDA, read_profile

REFERENCES = Path(__file__).resolve().parents[1] / "references"
MODES = {"T2VA": "text", "I2VA": "image", "FL2VA": "firstLast", "Ref2VA": "reference"}
IMPORT_LIMIT = 16 * 1024 * 1024
PACKAGE_LIMIT = 1024 * 1024  # Keep generated packages readable by older Studio versions.
MEDIA_FIELDS = {"image": "references", "video": "referenceVideos", "audio": "referenceAudios"}
LABELS = {"image": "Picture", "video": "Video", "audio": "Audio"}
EXTENSIONS = {"image": {".png", ".jpg", ".jpeg", ".webp"},
              "video": {".mp4", ".mov", ".webm", ".mkv"},
              "audio": {".wav", ".flac", ".mp3", ".ogg", ".opus", ".m4a", ".aac"}}
IMAGE_CODECS = {".png": "png", ".jpg": "mjpeg", ".jpeg": "mjpeg", ".webp": "webp"}
TOKEN = re.compile(r"\{\{(asset|subject):([\w-]+)\}\}")
MODEL_MARKUP = re.compile(r"<(?:Picture|Video|Audio|Subject)\b|</?d(?:>|\s)|\[Shot\s+\d+\]|\(S\d+\)|"
                          r"(?im:^\s*(?:subject_definitions|summary|retention_analysis|detailed_description|"
                          r"integrated_multimodal_description|overall_soundscape|non_diegetic_music):)")
VISIBLE_POLICIES = {"fully_preserved", "partially_preserved", "attribute_transfer", "weak_reference"}
AUDIO_POLICIES = {"fully_copy", "partially_copy", "reference", "weak_reference"}
ANCHORS = {"T2VA": (), "I2VA": ("first_frame",), "L2VA": ("last_frame",),
           "FL2VA": ("first_frame", "last_frame"), "Ref2VA": ()}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def json_bytes(data):
    return (json.dumps(data, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def dump(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(json_bytes(data))


def schema_check(filename, data):
    schema = load(REFERENCES / filename)
    Draft202012Validator.check_schema(schema)
    error = next(Draft202012Validator(schema).iter_errors(data), None)
    if error:
        raise ValueError(f"{filename} {error.json_path}: {error.message}")


def indexed(rows, label, key="id"):
    index = {row[key]: row for row in rows}
    require(len(index) == len(rows), f"Duplicate {label}")
    return index


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def media_info(path, kind):
    probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries",
                            "stream=codec_type,codec_name,width,height:format=duration", "-of", "json", str(path)],
                           capture_output=True, check=True, timeout=30)
    data = json.loads(probe.stdout)
    stream_type = "audio" if kind == "audio" else "video"
    require(any(stream["codec_type"] == stream_type for stream in data.get("streams", [])),
            f"Invalid {kind} input: {path.name}")
    if kind == "image":
        require(any(stream.get("codec_name") == IMAGE_CODECS[path.suffix.lower()]
                    for stream in data.get("streams", [])), f"Image format does not match extension: {path.name}")
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", str(path),
                        "-frames:v", "1", "-f", "null", "-"],
                       capture_output=True, check=True, timeout=30)
        return None
    seconds = float(data.get("format", {}).get("duration", 0))
    require(2 <= seconds <= 15, f"{kind} reference duration must be 2–15 seconds: {path.name}")
    return seconds


def inspect_assets(assets, root):
    result = {}
    for asset_id, asset in assets.items():
        raw = asset["path"]
        windows = PureWindowsPath(raw)
        require(not windows.anchor and not raw.startswith("~") and
                not re.search(r'[:<>|?*\x00-\x1f"]', raw) and ".." not in windows.parts,
                f"Invalid source path for {asset_id}")
        path = (root / Path(*windows.parts)).resolve(strict=True)
        require(path.is_relative_to(root) and path.is_file(), f"Source outside media root: {asset_id}")
        kind = asset["media"]
        require(path.suffix.lower() in EXTENSIONS[kind], f"Invalid {kind} extension: {asset_id}")
        require(file_hash(path) == asset["sha256"], f"SHA-256 mismatch: {asset_id}")
        if kind == "image":
            require(path.stat().st_size <= 256 * 1024 * 1024, f"Image is too large: {asset_id}")
        result[asset_id] = (path, media_info(path, kind))
    return result


def clock(ms):
    return f"{ms // 60000:02d}:{ms // 1000 % 60:02d}.{ms % 1000:03d}"


def compile_clip(clip, assets, media, entities, locked, consumed, prior):
    clip_id = clip["id"]
    mode, duration = clip["generation_mode"], clip["duration"]
    shots = indexed(clip["shots"], f"shot ID in {clip_id}")
    ordinals = {shot_id: index for index, shot_id in enumerate(shots, 1)}
    events = indexed(clip["events"], f"event ID in {clip_id}")
    refs = indexed(clip.get("references", []), f"reference ID in {clip_id}", "asset")
    anchors = {key: clip[key] for key in ("first_frame", "last_frame") if key in clip}
    require(tuple(anchors) == ANCHORS[mode] and bool(refs) == (mode == "Ref2VA"),
            f"Mode/assets mismatch: {clip_id}")
    require(all(asset in assets and assets[asset]["media"] == "image" for asset in anchors.values()),
            f"Missing or non-image frame: {clip_id}")
    require(len(set(anchors.values())) == len(anchors), f"Use a distinct ID for each frame slot: {clip_id}")
    require(all(asset in assets for asset in refs), f"Unknown reference asset: {clip_id}")
    bindings = {}
    counts = Counter()
    seconds = Counter()
    for asset in refs:
        kind = assets[asset]["media"]
        require(refs[asset]["policy"] in (AUDIO_POLICIES if kind == "audio" else VISIBLE_POLICIES),
                f"Invalid retention marker for {kind}: {asset}")
        counts[kind] += 1
        seconds[kind] += media[asset][1] or 0
        bindings[asset] = f"<{LABELS[kind]} {counts[kind]}>"
    require(len(refs) <= 12 and counts["image"] <= 9 and all(
        counts[kind] <= 3 and seconds[kind] <= 15 for kind in ("video", "audio")),
        f"Reference limits exceeded: {clip_id}")
    require(len({assets[asset]["sha256"] for asset in refs}) == len(refs),
            f"Duplicate reference bytes could change numbering during import: {clip_id}")
    event_driven = clip["continuity"].get("event_driven", False)
    require(not (event_driven and clip["continuity"].get("render_handoffs")),
            f"Event-driven shots must write the visible handoff into the first action: {clip_id}")
    source_only = {asset for asset, ref in refs.items() if ref.get("subject_source_only")}
    require(all(assets[asset]["media"] == "image" for asset in source_only),
            f"Subject-only source must be an image: {clip_id}")
    previous = clip["continuity"].get("from_previous")
    handoffs = {
        shot["id"]: shot["before_state"].strip()
        for index, shot in enumerate(shots.values())
        if clip["continuity"].get("render_handoffs") and (index or previous)
    }
    subject_ids = clip.get("subjects", [])
    require(all(subject in entities for subject in subject_ids), f"Unknown subject: {clip_id}")
    depicted = " ".join([clip["summary"], clip["style"], clip["soundscape"], clip["music"],
                        *(shot[field] for shot in shots.values() for field in ("description", "camera")),
                        *handoffs.values(),
                        *(event["action"] for event in events.values() if event_driven)])
    shot_events = {shot: [] for shot in shots}
    mentioned = {key for kind, key in TOKEN.findall(depicted) if kind == "subject"}
    mentioned.update(line["speaker"] for line in clip["dialogue"])
    labelled_subjects = {
        subject: f"<Subject {index}>" for index, subject in enumerate(
            (subject for subject in subject_ids if subject in mentioned and entities[subject][1].get("cover") in refs), 1)
    }
    subject_labels = {subject: labelled_subjects.get(subject, entities[subject][1]["name"])
                      for subject in subject_ids}

    def render(text):
        require(not MODEL_MARKUP.search(text), f"Use stable tokens and structured fields in {clip_id}")
        def substitute(match):
            lookup = bindings if match.group(1) == "asset" else subject_labels
            key = match.group(2)
            require(key in lookup, f"Unbound reference {key} in {clip_id}")
            require(match.group(1) != "asset" or key not in source_only,
                    f"Subject-only image must be used through a subject label: {clip_id}/{key}")
            return lookup[key]
        rendered = TOKEN.sub(substitute, text)
        require("{{" not in rendered and "}}" not in rendered, f"Malformed binding token in {clip_id}")
        return rendered

    def interval(item):
        shot = shots.get(item["shot"])
        require(shot is not None and shot["start_ms"] <= item["start_ms"] < item["end_ms"] <= shot["end_ms"],
                f"Event/dialogue outside shot in {clip_id}")

    last = 0
    state = None
    for shot in shots.values():
        require(last == shot["start_ms"] < shot["end_ms"], f"Invalid cut or time gap: {clip_id}")
        require(state is None or state == shot["before_state"],
                f"Discontinuous shot state: {clip_id}/{shot['id']}")
        last, state = shot["end_ms"], shot["after_state"]
    require(last == duration * 1000, f"Shots do not cover declared duration: {clip_id}")
    if previous:
        require(prior is not None and previous == prior["id"] and
                prior["shots"][-1]["after_state"] == clip["shots"][0]["before_state"],
                f"Discontinuous clip state: {previous} -> {clip_id}/{clip['shots'][0]['id']}")
    for event in events.values():
        interval(event)
        shot_events[event["shot"]].append(event)
        require(all(event[key] in entities for key in ("actor", "target", "instrument") if key in event),
                f"Unknown event entity: {clip_id}/{event['id']}")
        for relation in ("cause", "effect"):
            if relation in event:
                linked = events.get(event[relation])
                require(linked and linked != event, f"Unknown or self-linked event: {clip_id}/{event['id']}")
                before, after = (linked, event) if relation == "cause" else (event, linked)
                require(before["start_ms"] < after["start_ms"], f"Invalid event causality: {clip_id}")
                if event_driven:
                    require(before["end_ms"] <= after["start_ms"],
                            f"Cause overlaps its effect in event-driven output: {clip_id}/{event['id']}")
        require(set(event.get("reference_binding", [])) <= set(refs) | set(anchors.values()),
                f"Unbound event media: {clip_id}")
    require({event["shot"] for event in events.values()} == set(shots), f"Shot is missing an event: {clip_id}")

    speakers = {}
    dialogue = {shot: [] for shot in shots}
    for line in sorted(clip["dialogue"], key=lambda entry: entry["start_ms"]):
        interval(line)
        speaker = line["speaker"]
        require(speaker in entities and not MODEL_MARKUP.search(line["text"]), f"Invalid dialogue: {clip_id}")
        if intent_id := line.get("intent_line"):
            require(intent_id in locked and intent_id not in consumed and
                    all(line[k] == locked[intent_id][k] for k in ("text", "language")),
                    f"Locked dialogue changed, repeated or unknown: {clip_id}/{intent_id}")
            consumed.add(intent_id)
        speaker_label = subject_labels.get(speaker, entities[speaker][1]["name"])
        voice = speakers.setdefault(speaker, len(speakers) + 1)
        dialogue[line["shot"]].append(
            f"At {clock(line['start_ms'])}, {speaker_label} (S{voice}) says, <d>[{line['language']}] {line['text']}</d>")

    shot_lines = []
    for index, shot in enumerate(shots.values(), 1):
        cut = f" At {clock(shot['start_ms'])}," if index > 1 else ""
        style = f"{render(clip['style'])} " if index == 1 and mode != "Ref2VA" else ""
        words = " ".join(dialogue[shot["id"]])
        handoff = ""
        if shot["id"] in handoffs:
            state = handoffs[shot["id"]]
            require(state, f"Empty opening state: {clip_id}/{shot['id']}")
            rendered = render(state)
            punctuation = "" if rendered.endswith((".", "!", "?", "。", "！", "？")) else "."
            handoff = f"Opening state: {rendered}{punctuation} "
        actions = ""
        if event_driven:
            ordered = sorted(shot_events[shot["id"]], key=lambda event: event["start_ms"])
            require(len({event["start_ms"] for event in ordered}) == len(ordered),
                    f"Ambiguous event order: {clip_id}/{shot['id']}")
            clauses = [render(event["action"]).strip() for event in ordered]
            require(all(clause.endswith((".", "!", "?")) for clause in clauses),
                    f"Event-driven actions must be complete sentences: {clip_id}/{shot['id']}")
            actions = " ".join(clauses) + " "
        shot_lines.append(
            f"[Shot {index}]{cut} {style}{render(shot['camera'])} {handoff}"
            f"{actions}{render(shot['description'])} {words}".rstrip()
        )
    body = "\n".join(shot_lines)
    soundscape = render(clip["soundscape"])
    music = render(clip["music"])
    fields = {"overall_soundscape": soundscape, "non_diegetic_music": music}
    prefix = ""
    if refs:
        definitions = [f"{label} is {render(entities[subject][1]['description'])}, drawing appearance from "
                       f"{bindings[entities[subject][1]['cover']]}."
                       for subject, label in labelled_subjects.items()]
        retention = []
        for subject, label in labelled_subjects.items():
            reference = refs[entities[subject][1]["cover"]]
            appearance = ", ".join(f"[Shot {index}]" for index, line in enumerate(shot_lines, 1) if label in line)
            require(appearance, f"Subject absent from target shots: {subject}")
            retention.append(f"{label} (appears in {appearance}): {reference['policy']} - {render(reference['detail'])}")
        for asset, reference in refs.items():
            label = bindings[asset]
            require(all(shot in shots for shot in reference["shots"]), f"Unknown retention shot: {clip_id}")
            audio_track = assets[asset]["media"] == "audio" and (label in soundscape or label in music)
            linked = [subject_label for subject, subject_label in labelled_subjects.items()
                      if entities[subject][1].get("cover") == asset]
            for shot in reference["shots"]:
                line = shot_lines[ordinals[shot] - 1]
                require(audio_track or label in line or any(subject_label in line for subject_label in linked),
                        f"Reference {asset} absent from {clip_id}/{shot}")
            if asset in source_only:
                require(linked and all(any(subject_label in shot_lines[ordinals[shot] - 1]
                                           for subject_label in linked) for shot in reference["shots"]),
                        f"Subject-only image is not carried by a subject in its declared shots: {clip_id}/{asset}")
                continue
            definitions.append(f"{label} is {render(reference['definition'])}")
            appearance = ", ".join(f"[Shot {ordinals[shot]}]" for shot in reference["shots"])
            target = label if assets[asset]["media"] == "audio" else f"{label} (appears in {appearance})"
            retention.append(f"{target}: {reference['policy']} - {render(reference['detail'])}")
        task = clip.get("reference_task", "reference generation")
        require(task == "reference generation" or counts["video"], f"{task} requires video: {clip_id}")
        audio_policies = {ref["policy"] for asset, ref in refs.items() if assets[asset]["media"] == "audio"}
        if audio_policies & {"fully_copy", "partially_copy"}:
            task += " + audio reuse"
        elif audio_policies:
            task += " + audio reference"
        fields = {"subject_definitions": "\n".join(definitions), "summary": f"[{task}] {render(clip['summary'])}",
                  "retention_analysis": "\n".join(retention),
                  "detailed_description": f"{render(clip['style'])}\n{body}", **fields}
    else:
        fields = {"integrated_multimodal_description": body, **fields}
        if mode == "I2VA":
            prefix = "For the target video, at 0.00 seconds into the target video, <Picture 1> (from [Shot 1]) is fully referenced."
        if mode == "FL2VA":
            prefix = ("How the reference pictures align with the target video — Picture 1 (from Shot 1) "
                      "aligns with the 0.00-second mark of the target video; "
                      f"Picture 2 (from Shot {len(shots)}) aligns with the {duration:.2f}-second mark of the target video.")
        if mode == "L2VA":
            prefix = ("How the reference pictures align with the target video — "
                      f"<Picture 1> (from [Shot {len(shots)}]) aligns with the {duration:.2f}-second mark of the target video.")
        if anchors:
            bindings = {asset: f"<Picture {index}>" for index, asset in enumerate(anchors.values(), 1)}
    prompt = (prefix + "\n\n" if prefix else "") + "\n\n".join(
        f"{key}:\n{value}" if refs else f"{key}: {value}" for key, value in fields.items())
    require(clip.get("final_prompt", prompt) == prompt and clip.get("reference_mapping", bindings) == bindings,
            f"Stale compiled prompt or reference mapping: {clip_id}")
    return {**clip, "reference_mapping": bindings, "final_prompt": prompt}


def compile_document(document, media_root):
    schema_check("CONTEXT_IR_SCHEMA.json", document)
    assets = indexed(document["assets"], "asset ID")
    media = inspect_assets(assets, media_root.resolve(strict=True))
    tagged = [(kind, entity) for kind, field in (("character", "subjects"), ("scene", "scenes"), ("prop", "props"))
              for entity in document[field]]
    entities = {entity["id"]: (kind, entity) for kind, entity in tagged}
    require(len(entities) == len(tagged), "Duplicate entity ID")
    require(len({entity["name"].strip().lower() for _, entity in tagged}) == len(tagged), "Conflicting entity names")
    for _, entity in tagged:
        image_ids = set(entity.get("images", [])) | ({entity["cover"]} if "cover" in entity else set())
        require(all(asset in assets and assets[asset]["media"] == "image" for asset in image_ids),
                f"Unknown entity image: {entity['id']}")
    indexed(document["clips"], "clip ID")
    indexed([{"name": clip["name"].strip().lower()} for clip in document["clips"]], "clip name", "name")
    locked = indexed(document["user_intent"]["locked_dialogue"], "locked dialogue ID")
    consumed = set()
    clips = []
    for clip in document["clips"]:
        clips.append(compile_clip(clip, assets, media, entities, locked, consumed, clips[-1] if clips else None))
    require(consumed == set(locked), "Locked dialogue missing from timeline")
    return {**document, "clips": clips}, entities, media


def package_rows(clips, reference_package=None):
    for clip in clips:
        mode = clip["generation_mode"]
        prompt = clip["final_prompt"]
        require(mode in MODES, f"AI Studio folder importer has no {mode} input mode: {clip['id']}")
        require(4 <= clip["duration"] <= 11 and clip["aspect_ratio"] != "21:9",
                f"AI Studio H3 duration or aspect unsupported: {clip['id']}")
        require(len(prompt) <= 8000, f"AI Studio prompt exceeds 8000 characters: {clip['id']}")
        require("@" not in prompt, f"AI Studio reserves @ for entity resolution: {clip['id']}")
        require(clip["validation"]["semantic_status"] == "pass", f"Semantic review pending: {clip['id']}")
        if mode == "Ref2VA":
            counts = Counter(label.split()[0] for label in clip["reference_mapping"].values())
            require(counts["<Picture"] or counts["<Video"], f"Reference needs an image or video: {clip['id']}")
            if reference_package == DIALOGUE:
                require(counts["<Audio"], f"Locked dialogue needs an audio reference: {clip['id']}")
            if reference_package == VEDA:
                require(1 <= counts["<Picture"] <= 8, f"Veda requires 1–8 images: {clip['id']}")


def plan_package(doc, entities, media, profile, clips):
    assets = indexed(doc["assets"], "asset ID")
    kept = {}

    def include(asset_id):
        if asset_id not in kept:
            source = media[asset_id][0]
            digest = assets[asset_id]["sha256"]
            suffix = source.suffix.lower()
            require(suffix != ".opus", f"AI Studio needs an Ogg container with .ogg extension: {asset_id}")
            kept[asset_id] = f"media/{digest}{suffix}"
        return kept[asset_id]

    manifest = {"format": "ai-studio-shot-batch", "version": 1, "name": doc["project"]["name"],
                "shotOrder": "manifest",
                "generators": {}, "characters": [], "shots": [], "queue": {"create": True, "autoStart": False}}
    declarations = {}
    for clip in clips:
        mode = MODES[clip["generation_mode"]]
        require(mode in profile, f"Exact installed workflow/recipe pair missing for {mode}")
        manifest["generators"][mode] = {
            key: profile[mode][key] for key in ("workflowVersionId", "recipeId")
        }
        row = {"id": clip["id"], "name": clip["name"], "mode": mode, "prompt": clip["final_prompt"],
               "durationSeconds": clip["duration"], "aspectRatio": clip["aspect_ratio"],
               "resolutionPreset": clip.get("resolution_preset", "0.98")}
        if "seed" in clip:
            row["seed"] = clip["seed"]
        for source, target in (("first_frame", "firstFrame"), ("last_frame", "lastFrame")):
            if source in clip:
                row[target] = include(clip[source])
        if mode == "reference":
            refs = [item["asset"] for item in clip["references"]]
            for asset in refs:
                field = MEDIA_FIELDS[assets[asset]["media"]]
                row.setdefault(field, []).append(include(asset))
            for entity_id in clip.get("subjects", []):
                kind, entity = entities[entity_id]
                cover = entity.get("cover")
                if cover not in refs:
                    continue
                declaration = {"name": entity["name"], "kind": kind, "description": entity["description"],
                               "images": list(dict.fromkeys(include(asset) for asset in [cover, *entity.get("images", [])])),
                               "cover": include(cover)}
                declarations[entity_id] = declaration
                row.setdefault("characters", []).append(entity["name"])
        manifest["shots"].append(row)
    manifest["characters"] = list(declarations.values())
    return manifest, kept


def write_package(root, media, manifest, kept):
    schema_check("AI_STUDIO_IMPORT_SCHEMA.json", manifest)
    require(len(set(kept.values())) <= 500, "More than 500 media files in one queue package")
    require(len(json_bytes(manifest)) <= PACKAGE_LIMIT, "Manifest exceeds 1 MiB")
    for asset_id, relative in kept.items():
        target = root / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.exists():
            shutil.copyfile(media[asset_id][0], target)
        require(file_hash(target) == target.stem, f"Media changed while copying: {asset_id}")
    dump(root / "manifest.json", manifest)


def stage_package(root, doc, entities, media, profile, clips):
    write_package(root, media, *plan_package(doc, entities, media, profile, clips))


def package_plans(doc, entities, media, profile, clips):
    manifest, kept = plan_package(doc, entities, media, profile, clips)
    if len(json_bytes(manifest)) <= PACKAGE_LIMIT and len(set(kept.values())) <= 500 and len(manifest["characters"]) <= 100:
        yield manifest, kept
        return
    require(len(clips) > 1, f"Single shot exceeds AI Studio package limits: {clips[0]['id']}")
    middle = len(clips) // 2
    for half in (clips[:middle], clips[middle:]):
        yield from package_plans(doc, entities, media, profile, half)


def publish(document, entities, media, profile, output, reference_package=None):
    clips = document["clips"]
    reference_identity = profile.get("reference", {})
    package_rows(clips, reference_package or reference_identity.get("packageName"))
    output = output.resolve()
    require(not output.exists(), f"Output already exists: {output}")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="h3-stage-", dir=output.parent) as temp:
        stage = Path(temp) / "result"
        plans = [plan for index in range(0, len(clips), 100)
                 for plan in package_plans(document, entities, media, profile, clips[index:index + 100])]
        folders = []
        for index, (manifest, kept) in enumerate(plans, 1):
            name = "production_package" if len(plans) == 1 else f"production_package/{index:03d}"
            write_package(stage / name, media, manifest, kept)
            folders.append(name)
        dump(stage / "source_context" / "context-ir.json", document)
        dump(stage / "validation" / "report.json", {"hard_checks": "PASS", "ai_studio": "NOT_RUN",
             "video_quality": "NOT_RUN", "packages": folders,
             "clips": {clip["id"]: clip["validation"] for clip in clips}})
        stage.rename(output)
    return folders


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ir", type=Path)
    parser.add_argument("--media-root", type=Path)
    parser.add_argument("--compiled", type=Path)
    parser.add_argument("--output", type=Path)
    exact = parser.add_mutually_exclusive_group()
    exact.add_argument("--database", type=Path)
    exact.add_argument("--profile", type=Path)
    parser.add_argument("--reference-package", choices=REFERENCE_PACKAGES)
    parser.add_argument("--first-last-package", choices=FIRST_LAST_PACKAGES)
    args = parser.parse_args()
    try:
        require(not args.output or args.database or args.profile, "Packaging needs the target database or exact-pair profile")
        require(not (args.reference_package or args.first_last_package) or args.database,
                "An exact package selection needs the target database")
        require(not args.compiled or not args.compiled.exists(), "Compiled output already exists")
        document, entities, media = compile_document(load(args.ir), args.media_root or args.ir.parent)
        folders = []
        if args.output:
            profile = (read_profile(args.database, args.reference_package, args.first_last_package)
                       if args.database else load(args.profile))
            if args.profile and any(clip["generation_mode"] == "Ref2VA" for clip in document["clips"]):
                package_name = profile.get("reference", {}).get("packageName")
                require(isinstance(package_name, str) and package_name.strip(),
                        "Reference profiles must declare packageName from the target catalog; regenerate the profile or use --database")
            folders = publish(document, entities, media, profile, args.output, args.reference_package)
        if args.compiled:
            dump(args.compiled, document)
        print(json.dumps({"status": "PASS", "clips": len(document["clips"]), "packages": folders}))
    except (ValueError, KeyError, OSError, sqlite3.Error, subprocess.SubprocessError) as error:
        parser.exit(1, f"H3 validation failed: {error}\n")


if __name__ == "__main__":
    main()
