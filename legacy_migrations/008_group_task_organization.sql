CREATE TABLE group_task_categories (
    id SERIAL PRIMARY KEY,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    UNIQUE (group_id, id)
);

CREATE UNIQUE INDEX group_task_categories_group_name
    ON group_task_categories (group_id, lower(name));

ALTER TABLE group_problems
    ADD COLUMN category_id INTEGER,
    ADD COLUMN due_date DATE,
    ADD CONSTRAINT group_problems_category_fkey
        FOREIGN KEY (group_id, category_id) REFERENCES group_task_categories (group_id, id);
