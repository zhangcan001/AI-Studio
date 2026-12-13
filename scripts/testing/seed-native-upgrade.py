"""Create and hold an owned prior-migration SQLite fixture with a WAL-only marker."""
import hashlib
import pathlib
import sqlite3
import sys
import time

root, migrations = map(pathlib.Path, sys.argv[1:3])
prefix = int(sys.argv[3]) if len(sys.argv) > 3 else 56
if prefix not in (55, 56):
    raise ValueError("Only audited 055/056 upgrade fixtures are supported")
assert root.name == "data"
assert root.parent.name.startswith("ai-studio-r01-03-native-")
assert not (root / "app.db").exists()
c = sqlite3.connect(root / "app.db")
c.execute("PRAGMA journal_mode=WAL")
c.execute("PRAGMA wal_autocheckpoint=0")
c.execute("PRAGMA foreign_keys=ON")
c.execute("""CREATE TABLE _sqlx_migrations (
 version BIGINT PRIMARY KEY, description TEXT NOT NULL, installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
 success BOOLEAN NOT NULL, checksum BLOB NOT NULL, execution_time BIGINT NOT NULL
)""")
applied = []
for m in sorted(migrations.glob("*.sql")):
    version, desc = m.stem.split("_", 1)
    if int(version) > prefix:
        break
    text = m.read_bytes()
    c.executescript(text.decode("utf-8"))
    c.execute("INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time) VALUES(?,?,1,?,0)",
              (int(version), desc.replace("_", " "), hashlib.sha384(text).digest()))
    applied.append(int(version))
c.commit()
assert applied[-1] == prefix
c.execute("PRAGMA wal_checkpoint(TRUNCATE)")
pid = "prj_00111111-2222-4333-8444-555555555555"
project_root = root / "projects" / pid
project_root.mkdir(parents=True)
c.execute("INSERT INTO projects(id,name,root_path,created_at,updated_at) VALUES (?,?,?,?,?)",
          (pid, "WAL-only isolated upgrade marker", str(project_root), "2026-12-13T04:00:00Z", "2026-12-13T04:00:00Z"))
c.commit()
assert (root / "app.db-wal").stat().st_size > 32
(root / "seed-ready").write_text(pid, encoding="utf-8")
time.sleep(150)
