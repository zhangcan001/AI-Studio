"""SQLite-only contract; creates no on-disk database and reads no user data."""
from pathlib import Path
import sqlite3

REPO = Path(__file__).resolve().parents[2]
MIGRATIONS = REPO / "src-tauri" / "migrations"
REPORT = REPO / "src-tauri/src/infrastructure/database/repositories/project_integrity.sql"

def run():
    db = sqlite3.connect(":memory:")
    db.execute("PRAGMA foreign_keys=ON")
    scripts = sorted(MIGRATIONS.glob("*.sql"))
    guard_056, = (p for p in scripts if p.name.startswith("056_"))
    guard_057, = (p for p in scripts if p.name.startswith("057_"))
    for p in scripts:
        if p.name < "056":
            db.executescript(p.read_text(encoding="utf-8"))
    db.executescript("""
      INSERT INTO projects(id,name,root_path,created_at,updated_at)
      VALUES ('p-a','A','a','0','0'),('p-b','B','b','0','0');
      INSERT INTO workflows(id,name,category,mode,created_at,updated_at)
      VALUES('w','W','video','video','0','0'),('other-w','X','video','video','0','0');
      INSERT INTO workflow_versions(id,workflow_id,version,api_workflow_json,workflow_sha256,created_at)
      VALUES('v1','w','1','{}','v1','0'),('v2','other-w','1','{}','v2','0');
      INSERT INTO recipes(id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at)
      VALUES('r1','v1','1',1,'','r1','0'),('r2','v2','1',1,'','r2','0');
      INSERT INTO tasks(id,project_id,workflow_id,workflow_version_id,recipe_id,status,created_at)
      VALUES('old-task','p-a','w','v1','r2','RUNNING','0'),
      ('foreign-task','p-b','w','v1','r1','SUCCEEDED','0'),
      ('good-task','p-a','w','v1','r1','SUCCEEDED','0');
      INSERT INTO production_batches(id,project_id,name,status,created_at,updated_at)
      VALUES ('a','p-a','A','PAUSED','0','0'),('b','p-b','B','PAUSED','0','0');
      INSERT INTO production_batch_items(id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,task_id,project_id,created_at,updated_at)
      VALUES ('old-scope','a',0,'v1','r1','{}','RUNNING','foreign-task','p-b','0','0'),
             ('old-null','a',1,'v1','r1','{}','PENDING',NULL,NULL,'0','0');
      INSERT INTO assets (id,project_id,type,name,storage_path,sha256,created_at,updated_at)
      VALUES ('valid-image','p-a','image','safe.png','a.png','hash','0','0'),
             ('foreign-image','p-b','image','foreign.png','b.png','hash','0','0');
      INSERT INTO shots(id,project_id,ordinal,name,prompt_text,selected_image_asset_id,created_at,updated_at)
      VALUES ('old-shot','p-a',0,'A','not a report field','foreign-image','0','0'),
             ('good-shot','p-a',1,'B','not a report field',NULL,'0','0');
      INSERT INTO shot_generation_links(id,shot_id,stage,production_batch_item_id,created_at)
      VALUES('old-link','good-shot','video','old-null','0');
    """)
    report = REPORT.read_text(encoding="utf-8")
    before = db.execute(report, ("p-a", None, None, None, 100)).fetchall()
    assert ("TASK_RECIPE_PAIR", "old-task") in before, before
    assert ("BATCH_ITEM_TASK_SCOPE", "old-scope") in before, before
    assert ("BATCH_ITEM_PROJECT_MISMATCH", "old-scope") in before
    assert ("BATCH_ITEM_PROJECT_LEGACY_NULL", "old-null") in before
    assert ("SHOT_SELECTED_RESULT_SCOPE", "old-shot") in before
    assert not db.execute(report, ("p-b", None, None, None, 100)).fetchall()
    assert not db.execute("PRAGMA foreign_key_check").fetchall()
    db.executescript(guard_056.read_text(encoding="utf-8"))
    assert db.execute(report, ("p-a", None, None, None, 100)).fetchall() == before
    first = db.execute(report, ("p-a", None, None, None, 2)).fetchall()
    assert first + db.execute(report, ("p-a", None, *first[-1], 100)).fetchall() == before

    def reject(expected, sql, args=()):
        try:
            db.execute(sql, args)
        except sqlite3.IntegrityError as e:
            assert expected in str(e), (expected, str(e), sql)
        else:
            raise AssertionError((expected, sql))

    # Reproduce the 056 hole with a real referenced no-Task item: all foreign
    # keys are valid but the reverse shot association crosses project scope.
    db.executescript("""
      INSERT INTO production_batches(id,project_id,name,status,created_at,updated_at)
        VALUES ('a2','p-a','A2','READY','0','0');
      INSERT INTO production_batch_items(id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,created_at,updated_at)
        VALUES ('moved','a',2,'v1','r1','{}','PENDING','0','0'),
               ('stable','a',3,'v1','r1','{}','PENDING','0','0');
      INSERT INTO shot_generation_links(id,shot_id,stage,production_batch_item_id,created_at)
        VALUES ('moved-link','good-shot','video','moved','0'),('stable-link','good-shot','video','stable','0');
    """)
    assert db.execute(report, ("p-a", None, None, None, 100)).fetchall() == before
    move = "UPDATE production_batch_items SET batch_id=?,project_id=? WHERE id=?"
    db.execute(move, ("b", "p-b", "moved"))
    legacy = db.execute(report, ("p-a", None, None, None, 100)).fetchall()
    assert set(legacy) - set(before) == {("SHOT_QUEUE_ITEM_SCOPE", "moved-link")}
    assert not db.execute("PRAGMA foreign_key_check").fetchall()
    for path in scripts:
        if path.name >= guard_057.name:
            db.executescript(path.read_text(encoding="utf-8"))
    assert db.execute(report, ("p-a", None, None, None, 100)).fetchall() == legacy
    for target, project in (("a2", "p-a"), ("b", "p-b")):
        reject("IMMUTABLE_BATCH_ITEM_PARENT", move, (target, project, "stable"))
    assert db.execute("UPDATE production_batch_items SET batch_id=batch_id,status='FAILED' WHERE id IN ('moved','stable')").rowcount == 2
    assert db.execute("SELECT id,batch_id FROM production_batch_items WHERE id IN ('stable','moved') ORDER BY id").fetchall() == [
        ("moved", "b"), ("stable", "a")]
    assert db.execute(report, ("p-a", None, None, None, 100)).fetchall() == legacy
    db.execute("DELETE FROM production_batch_items WHERE id='moved'")
    assert db.execute("SELECT production_batch_item_id FROM shot_generation_links WHERE id='moved-link'").fetchone() == (None,)
    assert db.execute(report, ("p-a", None, None, None, 100)).fetchall() == before

    task = "INSERT INTO tasks(id,project_id,workflow_id,workflow_version_id,recipe_id,status,created_at) VALUES('new-task','p-a',?,'v1',?,'RUNNING','0')"
    reject("TASK_RECIPE_PAIR", task, ("w", "r2"))
    reject("TASK_RECIPE_PAIR", task, ("other-w", "r1"))
    db.execute(task, ("w", "r1"))
    db.execute("UPDATE tasks SET status='FAILED' WHERE id='old-task'")
    db.execute("UPDATE production_batch_items SET status='FAILED' WHERE id='old-scope'")
    db.execute("UPDATE production_batch_items SET task_id=NULL WHERE id='old-scope'")
    assert db.execute("SELECT status,task_id,project_id FROM production_batch_items WHERE id='old-scope'").fetchone()==("FAILED",None,"p-b")

    item = """INSERT INTO production_batch_items
      (id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,task_id,project_id,retry_of_item_id,submission_idempotency_key,created_at,updated_at)
      VALUES (?,?,?,'v1',?,'{}','PENDING',?,?,?,?,'0','0')"""
    reject("BATCH_ITEM_PROJECT", item, ("wrong", "a", 9, "r1", None, "p-b", None, None))
    reject("BATCH_ITEM_TASK_SCOPE", item, ("wrong", "a", 9, "r1", "foreign-task", "p-a", None, None))
    reject("BATCH_ITEM_RECIPE_PAIR", item, ("wrong", "a", 9, "r2", None, "p-a", None, None))
    reject("BATCH_ITEM_KEY_PROJECT", item, ("wrong", "a", 9, "r1", None, None, None, "key"))
    db.execute(item, ("pending", "a", 9, "r1", None, None, None, None))
    assert db.execute("SELECT project_id,task_id FROM production_batch_items WHERE id='pending'").fetchone()==("p-a",None)
    db.execute("UPDATE production_batch_items SET task_id='good-task' WHERE id='pending'")
    reject("BATCH_ITEM_TASK_SCOPE", "UPDATE production_batch_items SET task_id='foreign-task' WHERE id='pending'")
    db.execute("UPDATE production_batch_items SET status='FAILED' WHERE id='pending'")
    db.execute(item, ("retry", "a", 10, "r1", None, "p-a", "pending", "same-local"))
    reject("RETRY_FORK", item, ("wrong", "a", 11, "r1", None, "p-a", "pending", None))
    reject("RETRY_PARENT_INVALID", item, ("wrong", "b", 9, "r1", None, "p-b", "pending", None))
    reject("RETRY_PARENT_INVALID", "UPDATE production_batch_items SET retry_of_item_id='retry' WHERE id='pending'")
    db.execute(item, ("other-project-key","b",10,"r1",None,"p-b",None,"same-local"))
    reject("UNIQUE constraint", item, ("wrong","a",11,"r1",None,"p-a",None,"same-local"))

    reject("REFERENCED_WORKFLOW_PAIR", "UPDATE recipes SET workflow_version_id='v2' WHERE id='r1'")
    reject("REFERENCED_WORKFLOW_PAIR", "UPDATE workflow_versions SET workflow_id='other-w' WHERE id='v1'")
    reject("IMMUTABLE_PROJECT_OWNERSHIP", "UPDATE assets SET project_id='p-b' WHERE id='valid-image'")
    reject("SHOT_IMAGE_RESULT_SCOPE", "UPDATE shots SET selected_image_asset_id='foreign-image' WHERE id='good-shot'")
    reject("SHOT_REFERENCE_SCOPE", "INSERT INTO shot_reference_assets VALUES('good-shot','video','foreign-image',0)")
    db.execute("INSERT INTO shot_reference_assets VALUES('good-shot','video','valid-image',0)")
    reject("SHOT_TASK_SCOPE", "UPDATE shot_generation_links SET task_id='foreign-task' WHERE id='old-link'")
    reject("SHOT_QUEUE_ITEM_SCOPE", "UPDATE shot_generation_links SET production_batch_item_id='other-project-key' WHERE id='old-link'")
    reject("SHOT_INPUT_RECIPE_PAIR", """INSERT INTO shot_video_input_sets
      VALUES('p-a','good-shot','v1','r2','fresh',1,'0')""")
    db.execute("""INSERT INTO shot_video_input_sets VALUES('p-a','good-shot','v1','r1','fresh',1,'0')""")
    reject("SHOT_INPUT_ASSET_SCOPE", """INSERT INTO shot_video_input_assets
      VALUES('p-a','good-shot','v1','r1','reference_images',0,'foreign-image')""")
    db.execute("""INSERT INTO shot_video_input_assets VALUES('p-a','good-shot','v1','r1','reference_images',0,'valid-image')""")
    db.execute("DELETE FROM production_batches WHERE id='a'")
    assert db.execute("SELECT production_batch_item_id FROM shot_generation_links WHERE id='old-link'").fetchone()==(None,)
    assert db.execute("SELECT production_batch_item_id FROM shot_generation_links WHERE id='stable-link'").fetchone() == (None,)
    db.execute("DELETE FROM assets WHERE id='foreign-image'")
    assert db.execute("SELECT selected_image_asset_id FROM shots WHERE id='old-shot'").fetchone()==(None,)
    assert not db.execute("PRAGMA foreign_key_check").fetchall()
    print("PASS 056 to 057: preserved existing cross-project finding, denied same- and cross-project reparenting, legal status and cascades")
    print("PASS R11 historical anomalies retained, read scope/keyset, fresh relationship negatives, legal dispatch/retry, cascade cleanup")

if __name__ == "__main__":
    run()
