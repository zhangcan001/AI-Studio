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


def read_profile(database, reference_package=PACKAGES["reference"]):
    uri = Path(database).resolve(strict=True).as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as connection:
        profile = {}
        for mode, package in {**PACKAGES, "reference": reference_package}.items():
            rows = connection.execute("""
                SELECT v.id, r.id FROM workflows w
                JOIN workflow_versions v ON v.id = w.current_version_id
                JOIN recipes r ON r.workflow_version_id = v.id
                LEFT JOIN workflow_runtime_states s ON s.workflow_version_id = v.id
                WHERE v.package_name = ? AND w.library_state = 'ACTIVE' AND COALESCE(s.enabled, 1) = 1
                    AND COALESCE(s.archived, 0) = 0
            """, (package,)).fetchall()
            if len(rows) == 1:
                version, recipe = rows[0]
                profile[mode] = {"workflowVersionId": version, "recipeId": recipe}
            elif rows:
                raise ValueError(f"Ambiguous active recipe for package {package}")
    return profile


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path)
    parser.add_argument("--reference-package", choices=(PACKAGES["reference"], VEDA), default=PACKAGES["reference"])
    args = parser.parse_args()
    print(json.dumps(read_profile(args.database, args.reference_package), indent=2))
