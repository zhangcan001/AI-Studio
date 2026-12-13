-- Separate local import receipts from executable folder import intents.
ALTER TABLE folder_batch_import_operations ADD COLUMN source TEXT NOT NULL DEFAULT 'folder'
    CHECK (source IN ('folder','board'));
CREATE INDEX idx_import_operation_project_source_created
    ON folder_batch_import_operations (project_id,source,created_at DESC,id DESC);

