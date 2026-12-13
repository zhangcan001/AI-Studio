-- Local-only durable intents. No replay or auto-cleanup is attached to this table.
CREATE TABLE folder_batch_import_operations (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    manifest_sha256 TEXT NOT NULL,
    selection_sha256 TEXT NOT NULL,
    stage TEXT NOT NULL DEFAULT 'A',
    status TEXT NOT NULL DEFAULT 'writing'
        CHECK (status IN ('writing','completed','compensated','partial','reviewed')),
    reservations_json TEXT NOT NULL CHECK (json_valid(reservations_json)),
    receipt_json TEXT CHECK (receipt_json IS NULL OR json_valid(receipt_json)),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE INDEX folder_batch_import_pending ON folder_batch_import_operations(project_id, status, created_at);
