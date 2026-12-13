"""Isolated SQL facts contract for the run summary (never connects to a real library)."""
import sqlite3
import statistics
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MIGRATIONS = ROOT / "src-tauri/migrations"
QUERY = (ROOT / "src-tauri/src/infrastructure/database/repositories/run_summary_facts.sql").read_text(encoding="utf8")
TS = "2026-12-13T01:00:00+00:00"


def fixture(legacy=False):
    db = sqlite3.connect(":memory:")
    db.row_factory = sqlite3.Row
    db.execute("PRAGMA foreign_keys=ON")
    for step in sorted(MIGRATIONS.glob("*.sql")):
        if legacy and step.name >= "056":
            continue
        db.executescript(step.read_text(encoding="utf8"))
    for project in ("local-a", "local-b"):
        db.execute("INSERT INTO projects (id,name,root_path,created_at,updated_at) VALUES (?,?,?,?,?)",
                   (project, project, "synthetic", TS, TS))
    db.execute("INSERT INTO workflows (id,name,category,mode,created_at,updated_at) VALUES ('wf','Test','image','image',?,?)", (TS, TS))
    db.execute("INSERT INTO workflow_versions (id,workflow_id,version,api_workflow_json,workflow_sha256,created_at) VALUES ('ver','wf','1','{}','test',?)", (TS,))
    db.execute("INSERT INTO recipes (id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at) VALUES ('recipe','ver','1',1,'','test',?)", (TS,))
    return db


def batch(db, ident, status, project="local-a", archive=False, hide=False):
    db.execute("""INSERT INTO production_batches (id,project_id,name,status,created_at,updated_at,archived_at,history_hidden_at)
                  VALUES (?,?,?,?,?,?,?,?)""",
               (ident, project, ident, status, TS, TS, TS if archive or hide else None, TS if hide else None))


def task(db, ident, status, project="local-a"):
    db.execute("""INSERT INTO tasks (id,project_id,workflow_id,workflow_version_id,recipe_id,status,created_at)
                  VALUES (?,?,'wf','ver','recipe',?,?)""", (ident, project, status, TS))


def item(db, ident, batch_id, status, ordinal, task_id=None, retry=None, payload="bad legacy json"):
    db.execute("""INSERT INTO production_batch_items
                  (id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,task_id,retry_of_item_id,created_at,updated_at)
                  VALUES (?,?,?,'ver','recipe',?,?,?,?,?,?)""", (ident, batch_id, ordinal, payload, status, task_id, retry, TS, TS))


def facts(db, *, root_selection=0, last=(None, None, None)):
    return db.execute(QUERY, ("local-a", root_selection, *last)).fetchall()


def validate():
    db = fixture(legacy=True)
    assert facts(db) == []
    for ident, status in [("t-old", "FAILED"), ("t-new", "SUCCEEDED"), ("t-explicit-hide", "FAILED"),
                          ("t-ordinary-archive", "FAILED"), ("t-live", "RUNNING"), ("t-standalone", "CREATED")]:
        task(db, ident, status)
    task(db, "t-foreign", "RUNNING", "local-b")
    task(db, "t-user-hidden", "SUCCEEDED")
    db.execute("UPDATE tasks SET hidden_at=? WHERE id='t-user-hidden'", (TS,))
    batch(db, "b-retry", "COMPLETED")
    item(db, "i-old", "b-retry", "FAILED", 1, "t-old")
    item(db, "i-retry", "b-retry", "SUCCEEDED", 2, "t-new", "i-old")
    batch(db, "b-hidden", "COMPLETED", hide=True)
    item(db, "i-hidden", "b-hidden", "FAILED", 1, "t-explicit-hide")
    batch(db, "b-archived", "COMPLETED", archive=True)
    item(db, "i-archived", "b-archived", "FAILED", 1, "t-ordinary-archive")
    batch(db, "b-foreign", "RUNNING", "local-b")
    item(db, "i-foreign", "b-foreign", "DISPATCHED", 1, "t-foreign")
    batch(db, "b-live", "RUNNING")
    item(db, "i-live", "b-live", "DISPATCHED", 1, "t-live")
    batch(db, "b-queue-wait", "READY")
    item(db, "i-wait", "b-queue-wait", "PENDING", 1)
    db.execute("""INSERT INTO production_deferred_starts (batch_id,project_id,state,requested_at,updated_at)
                  VALUES ('b-queue-wait','local-a','WAITING',?,?)""", (TS, TS))
    batch(db, "b-queue-ready", "READY")
    item(db, "i-ready", "b-queue-ready", "PENDING", 1)
    batch(db, "b-broken", "COMPLETED")
    item(db, "i-broken", "b-broken", "FAILED", 1, retry="absent-id")
    for step in sorted(MIGRATIONS.glob("*.sql")):
        if step.name >= "056":
            db.executescript(step.read_text(encoding="utf8"))


    # 51 newer runs put the parent outside recent scope. Only its persisted
    # stage-to-batch link should make it visible and suppress the child.
    for ident, created in [("old-parent", "2020-01-01T00:00:00+00:00")] + [
        (f"run-{i:02}", TS) for i in range(51)
    ]:
        db.execute("""INSERT INTO production_runs (id,project_id,name,status,created_at,updated_at)
                      VALUES (?,'local-a',?,'READY',?,?)""", (ident, ident, created, TS))
    db.execute("""INSERT INTO production_stages (id,run_id,ordinal,stage_type,status,production_batch_id,
                  frozen_config_json,created_at,updated_at) VALUES
                  ('stage-old','old-parent',0,'KREA2_IMAGE_GENERATION','RUNNING','b-live','bad-json',?,?)""", (TS, TS))

    rows = facts(db)
    by_id = {r["id"]: r for r in rows}
    assert len(rows) == len(by_id)
    assert {"b-live", "b-hidden", "b-foreign", "t-old", "t-new", "t-live", "t-foreign", "t-explicit-hide", "t-user-hidden"}.isdisjoint(by_id)
    assert {"old-parent", "t-ordinary-archive", "t-standalone"}.issubset(by_id)
    assert tuple(by_id["b-retry"][key] for key in ("total", "succeeded", "failed")) == (1, 1, 0)
    # Mapped outputs take priority over legacy source-task outputs. Count
    # only the winning attempt and never expose an asset id in the result.
    for ident, task_id in (("asset-old","t-old"),("asset-mapped","t-new"),("asset-extra","t-new")):
        db.execute("""INSERT INTO assets (id,project_id,type,name,storage_path,sha256,mime_type,
                      file_size,source_task_id,created_at,updated_at) VALUES
                      (?,'local-a','video',?,'synthetic.mp4','digest','video/mp4',1,?,?,?)""",
                   (ident, ident, task_id, TS, TS))
    db.execute("""INSERT INTO task_output_assets (task_id,output_id,ordinal,asset_id,created_at)
                  VALUES ('t-new','video',0,'asset-mapped',?)""", (TS,))
    counts = {r["id"]:r["result_count"] for r in facts(db)}
    assert counts["b-retry"] == 1
    assert by_id["b-broken"]["integrity_review"] == 1
    assert by_id["b-queue-wait"]["deferred_state"] == "WAITING"
    assert by_id["b-queue-ready"]["ready_for_user"] == 1
    assert by_id["old-parent"]["live_task_id"] == "t-live"
    for pivot in (rows[0], rows[25], rows[-1]):
        last = tuple(pivot[key] for key in ("updated_at", "source_rank", "id"))
        assert [r["id"] for r in facts(db, last=last)] == [r["id"] for r in rows[rows.index(pivot)+1:]]
    for offset in (0, 3, 25, len(rows) - 1):
        previous = (None, None, None) if not offset else tuple(
            rows[offset - 1][key] for key in ("updated_at", "source_rank", "id"))
        assert [tuple(row) for row in facts(db, root_selection=3, last=previous)] == [
            tuple(row) for row in facts(db, last=previous)[0:3]]
    # The activity candidate filter keeps legacy anomalies requiring review,
    # even if the underlying batch says completed, and excludes clean history.
    batch(db, "b-clean", "COMPLETED")
    item(db, "i-clean", "b-clean", "SUCCEEDED", 0)
    active = {r["id"]: r for r in facts(db, root_selection=1)}
    assert {"b-broken", "old-parent", "b-queue-wait", "b-queue-ready"}.issubset(active)
    assert {"b-clean", "t-ordinary-archive"}.isdisjoint(active)
    task(db, "older-active", "RUNNING")
    db.execute("UPDATE tasks SET created_at='2025-01-01T00:00:00+00:00' WHERE id='older-active'")
    for i in range(50):
        task(db, f"finished-{i:02}", "SUCCEEDED")
    assert "older-active" not in {r["id"] for r in facts(db)}
    assert "older-active" in {r["id"] for r in facts(db, root_selection=1)}
    assert not ({"values_json", "raw_error_json", "asset_id", "frozen_config_json"} & set(rows[0].keys()))
    assert any("idx_production_batches_project_archived_updated" in row[3] for row in
               db.execute("EXPLAIN QUERY PLAN " + QUERY, ("local-a", False, None, None, None)))
    print("PASS same-time cursor; old parent; hidden/archived; corrupt input; retry leaf; cross-project; queue without Task")



def validate_shots():
    import json

    db = fixture()
    for ident, project, ordinal in [("shot-a", "local-a", 0), ("shot-b", "local-a", 1),
                                    ("shot-c", "local-a", 2), ("shot-foreign", "local-b", 0)]:
        db.execute("""INSERT INTO shots (id,project_id,ordinal,name,prompt_text,created_at,updated_at)
                      VALUES (?,?,?,?,?,?,?)""", (ident, project, ordinal, ident, "not returned", TS, TS))
    batch(db, "b-local", "RUNNING")
    batch(db, "b-unlocated", "READY")
    batch(db, "b-foreign", "RUNNING", "local-b")
    item(db, "item-await", "b-local", "PENDING", 0)
    item(db, "item-ambiguous", "b-local", "DISPATCHING", 1)
    item(db, "item-unlocated", "b-unlocated", "PENDING", 0)
    item(db, "item-foreign", "b-foreign", "PENDING", 0)
    task(db, "finished-a", "SUCCEEDED")
    for ident, shot_id, task_id, item_id in [
        ("link-0", "shot-a", "finished-a", None), ("link-1", "shot-a", None, "item-await"),
        ("link-2", "shot-b", None, "item-ambiguous"), ("link-3", "shot-c", None, "item-ambiguous"),
        ("link-4", "shot-foreign", None, "item-foreign"),
    ]:
        db.execute("""INSERT INTO shot_generation_links (id,shot_id,stage,task_id,production_batch_item_id,created_at)
                      VALUES (?,?,'video',?,?,?)""", (ident, shot_id, task_id, item_id, TS))
    sql = (ROOT / "src-tauri/src/infrastructure/database/repositories/run_shot_facts.sql").read_text(encoding="utf8")
    rows = {row["shot_id"]: dict(row) for row in db.execute(sql, ("local-a", json.dumps(["shot-a", "shot-b","shot-foreign"])))}
    assert set(rows) == {"shot-a", "shot-b"}
    assert rows["shot-a"]["batch_id"] == "b-local" and rows["shot-a"]["state"] == "QUEUED"
    assert rows["shot-a"]["task_id"] is None  # never substitute the previous Task
    assert rows["shot-b"]["state"] == "UNKNOWN" and rows["shot-b"]["batch_id"] is None
    assert rows["shot-a"]["unlocated_active_count"] == 1

    def state():
        shot = db.execute(sql, ("local-a", '["shot-a"]')).fetchone()
        batch_status = next(r for r in facts(db, root_selection=1) if r["id"] == "b-local")
        return (shot["state"], shot["start_blocked"], shot["task_id"],
                batch_status["raw_status"], batch_status["deferred_state"])

    db.execute("UPDATE production_batches SET status='READY' WHERE id='b-local'")
    assert state() == ("QUEUED", 0, None, "READY", None)
    db.execute("""INSERT INTO production_deferred_starts(batch_id,project_id,state,requested_at,updated_at)
                  VALUES('b-local','local-a','WAITING',?,?)""", (TS, TS))
    assert state() == ("QUEUED", 0, None, "READY", "WAITING")
    db.execute("UPDATE production_deferred_starts SET state='BLOCKED' WHERE batch_id='b-local'")
    assert state() == ("PAUSED", 1, None, "READY", "BLOCKED")
    # Manual restart clears the persisted block; pending work still has no Task.
    db.execute("DELETE FROM production_deferred_starts WHERE batch_id='b-local'")
    db.execute("UPDATE production_batches SET status='RUNNING' WHERE id='b-local'")
    assert state() == ("QUEUED", 0, None, "RUNNING", None)
    db.execute("UPDATE production_batches SET status='PAUSED' WHERE id='b-local'")
    assert state() == ("PAUSED", 0, None, "PAUSED", None)
    print("PASS shot SQL: no-Task ready/wait/blocked/restart/pause, ambiguous off-page owner, unlocated work, cross-project rejection")


def measure():
    for size in (50, 500, 2000):
        db = fixture()
        for i in range(size):
            ident = f"B-{i:04}"
            batch(db, ident, "COMPLETED")
            item(db, f"I-{i:04}", ident, "SUCCEEDED", 0, payload="x" * 2048)
        def sample(mode):
            return db.execute(QUERY, ("local-a", mode, None, None, None)).fetchmany(31)
        assert [tuple(r) for r in sample(0)] == [tuple(r) for r in sample(31)]
        assert sample(1) == []
        def median(mode):
            elapsed = []
            for _ in range(5):
                start = time.perf_counter()
                sample(mode)
                elapsed.append((time.perf_counter() - start) * 1000)
            return statistics.median(elapsed)
        print(f"SQL only {size} completed batches: unbounded {median(0):.2f} ms; "
              f"bounded first 31 {median(31):.2f} ms; active {median(1):.2f} ms (0 rows)")


if __name__ == "__main__":
    validate()
    validate_shots()
    measure()

