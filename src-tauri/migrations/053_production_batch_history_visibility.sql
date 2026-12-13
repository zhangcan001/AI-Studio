-- Separate hiding a finished run from archiving a queue for later reuse.
ALTER TABLE production_batches ADD COLUMN history_hidden_at TEXT;
