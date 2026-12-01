INSERT INTO group_task_categories (group_id, name)
SELECT id, 'Ogólne' FROM groups
ON CONFLICT (group_id, lower(name)) DO NOTHING;

UPDATE group_problems AS task
SET category_id = category.id
FROM group_task_categories AS category
WHERE task.group_id = category.group_id
  AND lower(category.name) = lower('Ogólne')
  AND task.category_id IS NULL;

ALTER TABLE group_problems ALTER COLUMN category_id SET NOT NULL;

CREATE FUNCTION create_default_group_task_category() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO group_task_categories (group_id, name) VALUES (NEW.id, 'Ogólne');
    RETURN NEW;
END;
$$;

CREATE TRIGGER create_default_group_task_category
AFTER INSERT ON groups
FOR EACH ROW EXECUTE FUNCTION create_default_group_task_category();

CREATE FUNCTION assign_default_group_task_category() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    SELECT id INTO NEW.category_id
    FROM group_task_categories
    WHERE group_id = NEW.group_id AND lower(name) = lower('Ogólne');
    RETURN NEW;
END;
$$;

CREATE TRIGGER assign_default_group_task_category
BEFORE INSERT ON group_problems
FOR EACH ROW WHEN (NEW.category_id IS NULL)
EXECUTE FUNCTION assign_default_group_task_category();
