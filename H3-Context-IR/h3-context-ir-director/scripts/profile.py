"""Read exact built-in H3 workflow/recipe pairs from an explicitly supplied AI Studio database."""

import argparse
import json
import sqlite3
from contextlib import closing
from pathlib import Path

PACKAGES = {
    "text": "minimax_h3_fl2va_t2v_quality_2_2_0",
    "image": "minimax_h3_fl2va_i2v_quality_2_2_0",
    "firstLast": "minimax_h3_fl2va_first_last_quality_2_2_0",
    "reference": "minimax_h3_reference_video_quality_2_2_0",
}
VEDA = "minimax_h3_reference_veda_turbo_1_3_0"


CINEMA = "minimax_h3_reference_selflift_cinema_1_1_0"
ACTION = "minimax_h3_reference_action_apex_1_1_0"
DIALOGUE = "minimax_h3_reference_audiolock_dialogue_1_1_0"
SELFLIFT = "minimax_h3_fl2va_first_last_selflift_1_1_0"
REFERENCE_PACKAGES = (PACKAGES["reference"], CINEMA, ACTION, DIALOGUE, VEDA)
FIRST_LAST_PACKAGES = (PACKAGES["firstLast"], SELFLIFT)


def read_profile(database, reference_package=None, first_last_package=None, *, include_package=False):
    """Resolve canonical product artifacts. Explicit selections never fall through."""
    if reference_package is not None and reference_package not in REFERENCE_PACKAGES:
        raise ValueError(f"Unsupported reference package: {reference_package}")
    if first_last_package is not None and first_last_package not in FIRST_LAST_PACKAGES:
        raise ValueError(f"Unsupported first/last package: {first_last_package}")
    candidates = {
        "text": (PACKAGES["text"],),
        "image": (PACKAGES["image"],),
        "firstLast": (first_last_package,) if first_last_package else FIRST_LAST_PACKAGES,
        "reference": (reference_package,) if reference_package else (PACKAGES["reference"], CINEMA, ACTION),
    }
    uri = Path(database).resolve(strict=True).as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as connection:
        recipe_state_table = connection.execute(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_recipe_runtime_states'"
        ).fetchone()
        recipe_state_join = """
            LEFT JOIN workflow_recipe_runtime_states rs
              ON rs.workflow_version_id = v.id AND rs.recipe_id = r.id
        """ if recipe_state_table else ""
        recipe_state_filter = "AND COALESCE(rs.archived, 0) = 0" if recipe_state_table else ""
        rows = connection.execute(f"""
            SELECT a.package_name, v.id, r.id FROM workflows w
            JOIN workflow_versions v ON v.id = w.current_version_id AND v.workflow_id = w.id
            JOIN recipes r ON r.workflow_version_id = v.id
            JOIN workflow_runtime_artifacts a ON a.workflow_version_id = v.id AND a.recipe_id = r.id
            LEFT JOIN workflow_runtime_states s ON s.workflow_version_id = v.id
            {recipe_state_join}
            WHERE w.library_state = 'ACTIVE' AND a.source_kind = 'PRODUCT'
              AND a.package_name = v.package_name AND a.workflow_sha256 = v.workflow_sha256
              AND a.recipe_sha256 = r.recipe_sha256
              AND COALESCE(s.enabled, 1) = 1 AND COALESCE(s.archived, 0) = 0
            {recipe_state_filter}
        """).fetchall()
    profile = {}
    for mode, packages in candidates.items():
        for package in packages:
            pairs = {(v, r) for name, v, r in rows if name == package}
            if len(pairs) > 1:
                raise ValueError(f"Ambiguous active recipe for package {package}")
            if pairs:
                version, recipe = pairs.pop()
                profile[mode] = {"workflowVersionId": version, "recipeId": recipe}
                if include_package:
                    profile[mode]["packageName"] = package
                break
    for mode, requested in (("reference", reference_package), ("firstLast", first_last_package)):
        if requested and mode not in profile:
            raise ValueError(f"Exact installed workflow/recipe pair missing for {requested}")
    return profile


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path)
    parser.add_argument("--reference-package", choices=REFERENCE_PACKAGES)
    parser.add_argument("--first-last-package", choices=FIRST_LAST_PACKAGES)
    args = parser.parse_args()
    try:
        print(json.dumps(read_profile(args.database, args.reference_package, args.first_last_package, include_package=True), indent=2))
    except (OSError, sqlite3.Error, ValueError) as error:
        parser.exit(1, f"Profile lookup failed: {error}\n")
