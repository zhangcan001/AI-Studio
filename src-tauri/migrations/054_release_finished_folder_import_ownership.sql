-- Older builds kept ownership rows after the user reviewed an interruption.
-- Preserve operation history and release only completed/reviewed reservations.
DELETE FROM folder_import_owned_resources
WHERE operation_id IN (
    SELECT id FROM folder_batch_import_operations WHERE status IN ('completed', 'reviewed')
);
