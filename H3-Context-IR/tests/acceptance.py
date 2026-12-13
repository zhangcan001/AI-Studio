"""Build the 30-case corpus using synthetic media and the checked-in ImageGen still."""

import argparse
import copy
import json
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "h3-context-ir-director" / "scripts"))
import director
from profile import ACTION, CINEMA, DIALOGUE, SELFLIFT, VEDA, read_profile
from check_package import check


def png(path, foreground, radius, grid=False, triangle=False):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    width, height = 192, 108
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            dx, dy = x - width // 2, y - height // 2
            lit = x % 24 < 2 or y % 18 < 2 if grid else dx * dx + dy * dy <= radius * radius
            if triangle:
                lit = -22 <= dy <= 23 and abs(dx) <= (dy + 23) * 0.6
            rows.extend(foreground if lit else (16, 20, 33))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def make_assets(root):
    root.mkdir(parents=True, exist_ok=True)
    specs = [
        ("blue", "Character", (65, 145, 246), 17, False, False, "Small blue circular marker on a dark field."),
        ("amber", "Character", (236, 154, 57), 26, False, False, "Larger amber circular marker on a dark field."),
        ("grid", "Scene", (82, 127, 125), 0, True, False, "Muted teal rectangular grid on a dark field."),
        ("badge", "Prop", (174, 106, 228), 0, False, True, "Purple triangular marker on a dark field."),
    ]
    assets = []
    for name, category, color, radius, grid, triangle, observation in specs:
        path = root / f"{name}.png"
        png(path, color, radius, grid, triangle)
        assets.append(asset_record(path, name, category, observation, "CPU synthetic fixture"))
    still = root / "raincup.png"
    shutil.copyfile(ROOT / "tests" / "assets" / "raincup.png", still)
    assets.append(asset_record(still, "raincup", "First Frame",
                  "Matte teal cup with right-side handle, steam, oak sill and rain-streaked gray-blue window.", "Codex ImageGen"))
    return assets


def asset_record(path, name, category, observation, source, kind="image"):
    return {"id": name, "path": path.name, "sha256": director.file_hash(path), "category": category,
            "media": kind, "analysis": [{"text": observation, "provenance": "observed", "source": source}],
            "purpose": "Anchor or reference as assigned by the clip.", "retain": [observation], "allow_changes": []}


def make_document(assets):
    groups = director.load(ROOT / "tests" / "cases.json")
    doc = {"schema_version": "1.0", "project": {"id": "h3-acceptance", "name": "H3 acceptance corpus"},
           "user_intent": {"brief": "Thirty scripted acceptance requests", "claims": [], "locked_dialogue": []},
           "assets": assets, "subjects": [{"id": "Actor", "name": "Actor", "description": "The main on-screen performer."},
                {"id": "Blue", "name": "Blue Avatar", "description": "a character with a blue circular identity marker", "cover": "blue"},
                {"id": "Amber", "name": "Amber Avatar", "description": "a character with an amber circular identity marker", "cover": "amber"}],
           "scenes": [{"id": "Grid", "name": "Grid Hall", "description": "a room with muted teal floor markings", "cover": "grid"}],
           "props": [{"id": "Badge", "name": "Triangle Badge", "description": "a prop with a purple triangle symbol", "cover": "badge"}],
           "constraints": [], "clips": []}
    for group, rows in groups.items():
        for index, row in enumerate(rows, 1):
            case = f"{group}-{index:02}"
            title, brief, action, before, after, camera, sound, *extra = row
            duration = 8 if group == "continuity" else 5
            cut = 4000 if group == "continuity" else duration * 1000
            clip = {"id": case, "name": f"{case} {title}", "episode": group, "duration": duration,
                    "generation_mode": "T2VA", "aspect_ratio": "16:9", "resolution_preset": "0.4",
                    "style": "Natural motion with consistent lighting.", "summary": action,
                    "dialogue": [], "soundscape": sound, "music": "N/A",
                    "continuity": {"note": "Preserve the final state through the cut."},
                    "validation": {"semantic_status": "pass", "notes": ["Scripted fixture reviewed against its brief and media."]},
                    "shots": [], "events": []}
            doc["user_intent"]["claims"].append({"text": brief, "provenance": "user", "source": case})
            def beat(number, start, end, description, initial, final, framing):
                shot = f"s{number}"
                clip["shots"].append({"id": shot, "start_ms": start, "end_ms": end, "description": description,
                                      "before_state": initial, "after_state": final, "camera": framing})
                event = {"id": f"e{number}", "shot": shot, "start_ms": start, "end_ms": end, "actor": "Actor",
                         "action": description, "before_state": initial, "after_state": final}
                if number > 1:
                    event["cause"] = f"e{number - 1}"
                clip["events"].append(event)

            beat(1, 0, cut, action, before, after, camera)
            if group == "continuity":
                clip["continuity"]["render_handoffs"] = True
                if index == 3:
                    beat(2, cut, 6000, "The window swings open.", after, "Window open at dawn.",
                         "Cut to the matching closer angle.")
                    beat(3, 6000, duration * 1000, "A pale strip of dawn light reaches the floor.",
                         "Window open at dawn.", extra[2], "Floor-height view following the light.")
                else:
                    beat(2, cut, duration * 1000, extra[1], after, extra[2], "Cut to the matching closer angle.")
            elif extra:
                text = extra[0]
                doc["user_intent"]["locked_dialogue"].append({"id": case, "text": text, "language": "Chinese"})
                clip["dialogue"].append({"shot": "s1", "speaker": "Actor", "language": "Chinese", "text": text,
                                         "start_ms": 3000, "end_ms": 4900, "intent_line": case})
            if group == "frame":
                first, *last = [("raincup",), ("blue",), ("blue", "amber"), ("amber", "blue")][index - 1]
                clip.update(generation_mode="FL2VA" if last else "I2VA", first_frame=first)
                if last:
                    clip["last_frame"] = last[0]
            if group == "reference":
                ids = [("blue", "amber", "grid"), ("amber", "blue"),
                       ("grid", "blue", "amber"), ("badge", "blue", "amber")][index - 1]
                subjects = [["Blue", "Amber", "Grid"], ["Blue", "Amber"],
                            ["Blue", "Amber", "Grid"], ["Blue", "Amber", "Badge"]][index - 1]
                clip.update(generation_mode="Ref2VA", subjects=subjects,
                            references=[{"asset": media_id, "definition": next(asset["analysis"][0]["text"] for asset in assets if asset["id"] == media_id),
                                         "policy": "fully_preserved", "detail": "Retain the referenced marker or spatial layout.",
                                         "shots": ["s1"]} for media_id in ids])
                clip["events"][0].update(actor="Blue", target="Amber", reference_binding=list(ids))
            doc["clips"].append(clip)
    return doc


def build_suite(database, output):
    output.mkdir(parents=True, exist_ok=False)
    media_root = output / "source_media"
    document = make_document(make_assets(media_root))
    compiled, entities, media = director.compile_document(document, media_root)
    profile = read_profile(database)
    director.publish(compiled, entities, media, profile, output / "combined")
    for clip in compiled["clips"]:
        case = clip["id"]
        one = copy.deepcopy(compiled)
        one["clips"] = [clip]
        one["user_intent"]["claims"] = [claim for claim in one["user_intent"]["claims"] if claim["source"] == case]
        one["user_intent"]["brief"] = one["user_intent"]["claims"][0]["text"]
        one["user_intent"]["locked_dialogue"] = [line for line in one["user_intent"]["locked_dialogue"] if line["id"] == case]
        assets_used = set(clip["reference_mapping"])
        one["assets"] = [asset for asset in one["assets"] if asset["id"] in assets_used]
        for field in ("subjects", "scenes", "props"):
            one[field] = [entity for entity in one[field] if entity.get("cover") in assets_used or entity["id"] == "Actor"]
        if clip["generation_mode"] != "Ref2VA":
            for field in ("subjects", "scenes", "props"):
                one[field] = [entity for entity in one[field] if entity["id"] == "Actor"]
        director.publish(one, entities, media, profile, output / "cases" / case)


class Regressions(unittest.TestCase):
    def test_import_schema_accepts_per_shot_generator_and_ordered_media(self):
        manifest = {
            "format": "ai-studio-shot-batch", "version": 1, "name": "Mixed media",
            "generators": {}, "shots": [{
                "mode": "reference", "prompt": "The clock on <Video 1> ticks in time with <Audio 1>.",
                "generator": {"workflowVersionId": "wfv-test", "recipeId": "rcp-test"},
                "referenceVideos": ["media/clock.mp4"], "referenceAudios": ["media/tick.wav"],
            }],
        }
        director.schema_check("AI_STUDIO_IMPORT_SCHEMA.json", manifest)
        manifest["shots"][0]["referenceAudios"] = ["../outside.wav"]
        with self.assertRaises(ValueError):
            director.schema_check("AI_STUDIO_IMPORT_SCHEMA.json", manifest)

    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.temp.cleanup)
        cls.root = Path(cls.temp.name)
        cls.doc = make_document(make_assets(cls.root))

    def compile(self, change):
        doc = copy.deepcopy(self.doc)
        change(doc)
        return director.compile_document(doc, self.root)

    def test_01_missing_media(self):
        with self.assertRaises(FileNotFoundError):
            self.compile(lambda doc: doc["assets"][0].update(path="missing.png"))

    def test_02_path_traversal(self):
        with self.assertRaisesRegex(ValueError, "Invalid source path"):
            self.compile(lambda doc: doc["assets"][0].update(path="../outside.png"))

    def test_03_wrong_reference(self):
        with self.assertRaisesRegex(ValueError, "Unbound reference"):
            self.compile(lambda doc: doc["clips"][23]["shots"][0].update(description="{{asset:missing}}"))

    def test_04_duplicate_asset_ids(self):
        with self.assertRaisesRegex(ValueError, "Duplicate asset ID"):
            self.compile(lambda doc: doc["assets"].append(doc["assets"][0]))

    def test_05_timeline_overrun(self):
        with self.assertRaisesRegex(ValueError, "cover declared duration"):
            self.compile(lambda doc: doc["clips"][0]["shots"][0].update(end_ms=10000))

    def test_06_missing_keyframe(self):
        with self.assertRaisesRegex(ValueError, "Mode/assets mismatch"):
            self.compile(lambda doc: doc["clips"][21].pop("last_frame"))

    def test_07_mode_mismatch(self):
        with self.assertRaisesRegex(ValueError, "Mode/assets mismatch"):
            self.compile(lambda doc: doc["clips"][0].update(generation_mode="I2VA"))

    def test_08_identity_conflict(self):
        with self.assertRaisesRegex(ValueError, "Conflicting entity names"):
            self.compile(lambda doc: doc["subjects"][1].update(name=doc["subjects"][2]["name"]))

    def test_09_lost_dialogue(self):
        with self.assertRaisesRegex(ValueError, "Locked dialogue missing"):
            self.compile(lambda doc: doc["clips"][0]["dialogue"].clear())

    def test_10_unknown_field(self):
        with self.assertRaisesRegex(ValueError, "Additional properties"):
            self.compile(lambda doc: doc["clips"][0].update(queueStart=True))

    def test_11_unsupported_workflow(self):
        doc, entities, media = self.compile(lambda doc: None)
        with tempfile.TemporaryDirectory() as temp:
            output = Path(temp) / "result"
            with self.assertRaisesRegex(ValueError, "Exact installed workflow/recipe pair missing"):
                director.publish(doc, entities, media, {}, output)
            self.assertFalse(output.exists())

    def test_12_media_hash_changes(self):
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            self.compile(lambda doc: doc["assets"][0].update(sha256="f" * 64))

    def test_13_last_only_compiles_but_cannot_package(self):
        def last_only(doc):
            doc["clips"] = [doc["clips"][20]]
            doc["user_intent"]["locked_dialogue"] = []
            clip = doc["clips"][0]
            clip.update(generation_mode="L2VA", last_frame=clip.pop("first_frame"))
        doc, _, _ = self.compile(last_only)
        [clip] = doc["clips"]
        self.assertIn("<Picture 1> (from [Shot 1]) aligns with the 5.00-second", clip["final_prompt"])
        with self.assertRaisesRegex(ValueError, "no L2VA input mode"):
            director.package_rows([clip])

    def test_14_multimodal_numbering_and_package_slots(self):
        def multimodal(doc):
            audio, video = self.root / "test.wav", self.root / "test.mp4"
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2.5", str(audio)], check=True)
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=64x64:d=2.5", str(video)], check=True)
            doc["assets"].extend([asset_record(audio, "tone", "Reference Audio", "Steady tone.", "CPU fixture", "audio"),
                                  asset_record(video, "film", "Reference Video", "Uniform blue frame.", "CPU fixture", "video")])
            doc["clips"] = [doc["clips"][23]]
            doc["user_intent"]["locked_dialogue"] = []
            clip = doc["clips"][0]
            for asset in ("tone", "film"):
                policy = "reference" if asset == "tone" else "weak_reference"
                clip["references"].append({"asset": asset, "definition": "a test reference", "policy": policy,
                                           "detail": "Use as assigned.", "shots": ["s1"]})
            clip["soundscape"] = "Time the pulse from {{asset:tone}}."
            clip["shots"][0]["description"] += " Follow the blue color in {{asset:film}}."
        doc, entities, media = self.compile(multimodal)
        [clip] = doc["clips"]
        self.assertEqual(clip["reference_mapping"]["tone"], "<Audio 1>")
        self.assertEqual(clip["reference_mapping"]["film"], "<Video 1>")
        pair = {"workflowVersionId": "wfv-test", "recipeId": "rcp-test"}
        output = self.root / "mixed"
        director.publish(doc, entities, media, {"reference": pair}, output)
        package = output / "production_package"
        self.assertEqual(check(package)["files"], 5)
        shot = director.load(package / "manifest.json")["shots"][0]
        self.assertEqual(shot["prompt"], clip["final_prompt"])
        for key, label in (("referenceAudios", "Audio"), ("referenceVideos", "Video"), ("references", "Picture")):
            expected = [asset for asset, tag in clip["reference_mapping"].items() if tag.startswith(f"<{label} ")]
            self.assertTrue(expected)
            self.assertEqual([director.file_hash(package / rel) for rel in shot[key]],
                             [director.file_hash(media[asset][0]) for asset in expected])

    def test_chunk_by_serialized_size_preserves_order_and_unicode(self):
        doc, entities, media = self.compile(lambda doc: None)
        template = doc["clips"][0]
        doc["clips"] = [dict(template, id=f"clip-{i}", name=f"S1-{101 - i:03}", final_prompt="镜" * 8000)
                        for i in range(101)]
        profile = {"text": {"workflowVersionId": "wfv-test", "recipeId": "rcp-test"}}
        out = self.root / "split"
        folders = director.publish(doc, entities, media, profile, out)
        self.assertGreaterEqual(len(folders), 3)
        rows = []
        for folder in folders:
            path = out / folder / "manifest.json"
            self.assertLessEqual(path.stat().st_size, 1024 * 1024)
            manifest = director.load(path)
            self.assertEqual(manifest["shotOrder"], "manifest")
            chunk = manifest["shots"]
            self.assertLessEqual(len(chunk), 100)
            rows.extend(chunk)
        self.assertEqual([r["id"] for r in rows], [clip["id"] for clip in doc["clips"]])
        self.assertEqual([r["name"] for r in rows], [clip["name"] for clip in doc["clips"]])
        self.assertTrue(all(r["prompt"] == "镜" * 8000 for r in rows))

    def test_installed_profile_requires_active_exact_product_pairs(self):
        import sqlite3
        from contextlib import closing
        database = self.root / "profile.db"
        with closing(sqlite3.connect(database)) as db:
            db.executescript("""
                CREATE TABLE workflows(id, current_version_id, library_state);
                CREATE TABLE workflow_versions(id, workflow_id, package_name, workflow_sha256);
                CREATE TABLE workflow_runtime_states(workflow_version_id, enabled, archived);
                CREATE TABLE recipes(id, workflow_version_id, recipe_sha256);
                CREATE TABLE workflow_runtime_artifacts(workflow_version_id, recipe_id, package_name,
                    source_kind, workflow_sha256, recipe_sha256);
            """)
            for index, name in enumerate((ACTION, CINEMA, DIALOGUE, SELFLIFT, VEDA)):
                version, recipe = f"v{index}", f"r{index}"
                db.execute("INSERT INTO workflows VALUES(?, ?, 'ACTIVE')", (index, version))
                db.execute("INSERT INTO workflow_versions VALUES(?, ?, ?, 'wf')", (version, index, name))
                db.execute("INSERT INTO recipes VALUES(?, ?, 'recipe')", (recipe, version))
                db.execute("INSERT INTO workflow_runtime_artifacts VALUES(?, ?, ?, 'PRODUCT', 'wf', 'recipe')",
                           (version, recipe, name))
            db.commit()
            self.assertEqual(read_profile(database)["reference"], {"workflowVersionId": "v1", "recipeId": "r1"})
            self.assertEqual(read_profile(database)["firstLast"]["recipeId"], "r3")
            for index, name in enumerate((ACTION, CINEMA, DIALOGUE)):
                self.assertEqual(read_profile(database, name, SELFLIFT)["reference"]["recipeId"], f"r{index}")
            db.execute("INSERT INTO workflow_runtime_states VALUES('v1', 0, 0)")
            db.execute("UPDATE workflow_runtime_artifacts SET recipe_sha256='stale' WHERE recipe_id='r2'")
            db.execute("UPDATE workflows SET library_state='REMOVED' WHERE current_version_id='v3'")
            db.commit()
            self.assertEqual(read_profile(database), {"reference": {"workflowVersionId": "v0", "recipeId": "r0"}})
            for name in (CINEMA, DIALOGUE):
                with self.assertRaisesRegex(ValueError, "Exact installed"):
                    read_profile(database, name)

    def test_archived_recipe_is_not_exported_in_profile(self):
        import sqlite3
        from contextlib import closing
        database = self.root / "archive-profile.db"
        with closing(sqlite3.connect(database)) as db:
            db.executescript("""
                CREATE TABLE workflows(id, current_version_id, library_state);
                CREATE TABLE workflow_versions(id, workflow_id, package_name, workflow_sha256);
                CREATE TABLE workflow_runtime_states(workflow_version_id, enabled, archived);
                CREATE TABLE workflow_recipe_runtime_states(workflow_version_id, recipe_id, archived);
                CREATE TABLE recipes(id, workflow_version_id, recipe_sha256);
                CREATE TABLE workflow_runtime_artifacts(workflow_version_id, recipe_id, package_name,
                    source_kind, workflow_sha256, recipe_sha256);
            """)
            for index, name in enumerate((CINEMA, ACTION)):
                version, recipe = f"v{index}", f"r{index}"
                db.execute("INSERT INTO workflows VALUES(?, ?, 'ACTIVE')", (index, version))
                db.execute("INSERT INTO workflow_versions VALUES(?, ?, ?, 'wf')", (version, index, name))
                db.execute("INSERT INTO recipes VALUES(?, ?, 'recipe')", (recipe, version))
                db.execute("INSERT INTO workflow_runtime_artifacts VALUES(?, ?, ?, 'PRODUCT', 'wf', 'recipe')",
                           (version, recipe, name))
            db.execute("INSERT INTO workflow_recipe_runtime_states VALUES('v0', 'r0', 1)")
            db.commit()
        self.assertEqual(read_profile(database, include_package=True)["reference"],
                         {"workflowVersionId": "v1", "recipeId": "r1", "packageName": ACTION})
        with self.assertRaisesRegex(ValueError, "Exact installed"):
            read_profile(database, CINEMA)

    def test_dialogue_profile_requires_audio(self):
        doc, entities, media = self.compile(lambda doc: None)
        doc["clips"] = [doc["clips"][23]]
        profile = {"reference": {"workflowVersionId": "v", "recipeId": "r", "packageName": DIALOGUE}}
        output = self.root / "missing-audio-dialogue-profile"
        with self.assertRaisesRegex(ValueError, "audio reference"):
            director.publish(doc, entities, media, profile, output)
        self.assertFalse(output.exists())

    def test_dialogue_requires_audio_and_veda_counts_images_only(self):
        clip = dict(self.compile(lambda doc: None)[0]["clips"][23])
        with self.assertRaisesRegex(ValueError, "audio reference"):
            director.package_rows([clip], DIALOGUE)
        clip["reference_mapping"] = {str(i): f"<Picture {i}>" for i in range(1, 9)}
        clip["reference_mapping"]["voice"] = "<Audio 1>"
        director.package_rows([clip], VEDA)
        clip["reference_mapping"]["extra"] = "<Picture 9>"
        with self.assertRaisesRegex(ValueError, "Veda"):
            director.package_rows([clip], VEDA)

    def test_15_invalid_media_with_valid_hash(self):
        wrong = self.root / "invalid.png"
        wrong.write_text("hash matches this plain text", encoding="utf-8")
        with self.assertRaises((ValueError, subprocess.SubprocessError)):
            self.compile(lambda doc: doc["assets"][0].update(path=wrong.name, sha256=director.file_hash(wrong)))


class HandoffRegressions(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.doc = make_document(make_assets(self.root))
        self.doc["clips"] = [c for c in self.doc["clips"] if c["id"] == "continuity-01"]
        self.doc["user_intent"]["locked_dialogue"] = []
        self.clip = self.doc["clips"][0]

    def linked(self, state="The cup rests in her left hand."):
        next_clip = copy.deepcopy(self.clip)
        next_clip.update(id="next", name="Next")
        next_clip["continuity"]["from_previous"] = self.clip["id"]
        self.clip["shots"][-1]["after_state"] = state
        next_clip["shots"][0]["before_state"] = state
        self.doc["clips"].append(next_clip)
        return next_clip

    def prompts(self):
        return [c["final_prompt"] for c in director.compile_document(self.doc, self.root)[0]["clips"]]

    def test_intra_clip_cue_is_at_cut_only(self):
        expected = self.clip["shots"][1]["before_state"]
        first, second = [line for line in self.prompts()[0].splitlines() if "[Shot " in line]
        self.assertNotIn("Opening state:", first)
        self.assertIn("[Shot 2] At 00:04.000,", second)
        self.assertIn("Opening state: " + expected, second)

    def test_linked_opening_preserves_the_prop_and_its_holder(self):
        self.linked()
        first, next_prompt = self.prompts()
        self.assertNotIn("The cup rests in her left hand.", first)
        self.assertIn("Opening state: The cup rests in her left hand.", next_prompt.splitlines()[0])
        self.assertNotIn("left hand..", next_prompt)

    def test_conflicting_handoff_names_its_exact_boundary(self):
        self.linked()["shots"][0]["before_state"] = "The cup is on the table."
        with self.assertRaisesRegex(ValueError, "continuity-01 -> next/s1"):
            self.prompts()

    def test_opt_out_keeps_existing_prompt_byte_for_byte(self):
        self.clip["continuity"].pop("render_handoffs")
        original = self.prompts()[0]
        self.assertNotIn("Opening state:", original)
        self.clip["continuity"]["render_handoffs"] = False
        self.assertEqual(self.prompts()[0], original)

    def test_material_placeholder_cannot_leak_across_clip_boundary(self):
        self.linked("The cup rests beside {{asset:missing}}.")
        with self.assertRaisesRegex(ValueError, "Unbound reference missing in next"):
            self.prompts()

    def test_handoff_only_subject_gets_correct_label_after_reference_reordering(self):
        assets = make_assets(self.root)
        doc = make_document(assets)
        clips = [c for c in doc["clips"] if c["id"] in ("reference-01", "reference-02")]
        doc["clips"] = clips
        doc["user_intent"]["locked_dialogue"] = []
        state = "{{subject:Blue}} stands at frame left."
        clips[0]["shots"][-1]["after_state"] = state
        clips[1]["shots"][0]["before_state"] = state
        clips[1]["continuity"].update(from_previous=clips[0]["id"], render_handoffs=True)
        clips[1]["shots"][0]["description"] = "{{subject:Amber}} steps forward."
        compiled = director.compile_document(doc, self.root)[0]["clips"][1]["final_prompt"]
        self.assertIn("drawing appearance from <Picture 2>", compiled)
        self.assertIn("Opening state: <Subject 1> stands at frame left.", compiled)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "build":
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("database", type=Path)
        parser.add_argument("output", type=Path)
        args = parser.parse_args(sys.argv[2:])
        build_suite(args.database, args.output)
    else:
        unittest.main()
