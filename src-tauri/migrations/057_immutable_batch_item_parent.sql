-- Batch items are created with their definitive parent, including restore and retry.
-- Do not move an existing row: all reverse links rely on its parent's project.
-- Existing anomalies remain reportable; status writes and cascades stay valid.
CREATE TRIGGER immutable_batch_item_parent
BEFORE UPDATE OF batch_id ON production_batch_items
WHEN NEW.batch_id IS NOT OLD.batch_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_BATCH_ITEM_PARENT');
END;
