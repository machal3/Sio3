ALTER TABLE group_task_categories
    ADD COLUMN display_order INTEGER NOT NULL DEFAULT 1;

WITH ranked AS (
    SELECT
        id,
        ROW_NUMBER() OVER (PARTITION BY group_id ORDER BY lower(name), id)::int4 AS ord
    FROM group_task_categories
)
UPDATE group_task_categories AS c
SET display_order = ranked.ord
FROM ranked
WHERE c.id = ranked.id;

CREATE INDEX idx_group_task_categories_order
    ON group_task_categories (group_id, display_order ASC, id ASC);
