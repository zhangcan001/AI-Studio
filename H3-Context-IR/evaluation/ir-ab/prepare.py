"""Build the paired A/B production folder against one installed AI Studio recipe."""

import argparse
import hashlib
import random
import re
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "h3-context-ir-director" / "scripts"))
import check_package
import director
from profile import VEDA, read_profile

SEEDS = (1103, 2249, 4937)
SECTION_NAMES = ("subject_definitions", "summary", "retention_analysis", "detailed_description",
                 "overall_soundscape", "non_diegetic_music")
SECTIONS = re.compile(r"^(" + "|".join(SECTION_NAMES) + r"):$", re.MULTILINE)
CUTS = re.compile(r"^\[Shot (\d+)\](?: At (\d\d:\d\d\.\d{3}),)?", re.MULTILINE)
COMPILER_SHA256 = "a62dfd18c50b9b2503a2f91460102e2fc5ed2edf218a718c6e32d4da207d61d4"


def prompt_hash(prompt):
    return hashlib.sha256(prompt.encode("utf-8")).hexdigest()


def freeze_workflow(database, pair):
    uri = database.resolve(strict=True).as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as connection:
        row = connection.execute("""
            SELECT v.workflow_sha256, r.recipe_sha256, r.recipe_yaml
            FROM workflow_versions v JOIN recipes r ON r.workflow_version_id = v.id
            WHERE v.id = ? AND r.id = ?
        """, (pair["workflowVersionId"], pair["recipeId"])).fetchone()
    director.require(row is not None, "The selected workflow/recipe pair changed during preparation")
    graph, recipe, recipe_yaml = row
    director.require(re.search(r"(?m)^\s*- source: seed\s*$", recipe_yaml), "Recipe must bind the supplied seed")
    return {"package": VEDA, "pair": pair, "workflow_sha256": graph, "recipe_sha256": recipe}


def prepare(database, output):
    authored = director.load(ROOT / "context-ir.json")
    compiled = director.load(ROOT / "compiled-b.json")
    director.require(authored == {**compiled, "clips": [
        {key: value for key, value in clip.items() if key not in ("reference_mapping", "final_prompt")}
        for clip in compiled["clips"]]}, "The frozen B prompts belong to a different source IR")
    media = director.inspect_assets(director.indexed(compiled["assets"], "asset ID"), ROOT / "media")
    entities = {entity["id"]: ("character", entity) for entity in compiled["subjects"]}
    profile = read_profile(database, VEDA)
    director.require("reference" in profile, f"The target database needs active package {VEDA}")
    workflow = freeze_workflow(database, profile["reference"])
    rng = random.Random(20261205)
    clips = []
    key = []
    for clip in compiled["clips"]:
        case = clip["id"]
        prompts = {"A": (ROOT / "direct" / f"{case}.txt").read_text(encoding="utf-8").strip(),
                   "B": clip["final_prompt"]}
        marker_order = [(str(index), director.clock(shot["start_ms"]) if index > 1 else "")
                        for index, shot in enumerate(clip["shots"], 1)]
        for prompt in prompts.values():
            director.require(tuple(SECTIONS.findall(prompt)) == SECTION_NAMES, f"Wrong six-section format: {case}")
            director.require(CUTS.findall(prompt) == marker_order, f"Cut times differ from the shared brief: {case}")
            pictures = set(re.findall(r"<Picture \d+>", prompt))
            director.require(pictures == set(clip["reference_mapping"].values()), f"Picture mapping mismatch: {case}")
        director.require(prompts["A"] != prompts["B"], f"Arms must use different prompt text: {case}")
        for seed in SEEDS:
            arms = ["A", "B"]
            rng.shuffle(arms)
            for position, arm in enumerate(arms, 1):
                blind_id = f"relay-{case}-{seed}-{position}"
                clips.append({**clip, "id": blind_id, "name": blind_id, "seed": seed, "final_prompt": prompts[arm]})
                key.append({"id": blind_id, "case": case, "seed": seed, "arm": arm,
                            "prompt_sha256": prompt_hash(prompts[arm])})

    output = output.resolve()
    director.require(not output.exists(), f"Output already exists: {output}")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="relay-ab-", dir=output.parent) as temp:
        stage = Path(temp) / "result"
        package = stage / "production_package"
        director.package_rows(clips)
        director.stage_package(package, compiled, entities, media, profile, clips)
        manifest = director.load(package / "manifest.json")
        for index in range(0, len(key), 2):
            left, right = manifest["shots"][index:index + 2]
            excluded = {"id", "name", "prompt"}
            director.require({k: v for k, v in left.items() if k not in excluded} ==
                             {k: v for k, v in right.items() if k not in excluded},
                             f"Unequal inputs for pair beginning with {left['id']}")
        checks = check_package.check(package)
        director.dump(stage / "review" / "unblind-after-review.json", key)
        director.dump(stage / "validation" / "preflight.json", {
            **checks, "matched_pairs": len(key) // 2, "seeds": SEEDS, "workflow": workflow,
            "b_compiler_sha256": COMPILER_SHA256, "manifest_sha256": director.file_hash(package / "manifest.json"),
            "source_media_sha256": {asset["id"]: asset["sha256"] for asset in compiled["assets"]},
            "video_generation": "NOT_RUN", "blinded_review": "NOT_RUN",
        })
        stage.rename(output)
    print(f"Prepared {len(key) // 2} pairs in {output / 'production_package'}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--database", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        prepare(args.database, args.output)
    except (ValueError, KeyError, OSError, sqlite3.Error, subprocess.SubprocessError) as error:
        parser.exit(1, f"A/B preparation failed: {error}\n")
