-- Rola ćwiczeniowca: zarządza własnymi grupami i zadaniami, korzysta z publicznej bazy zadań
-- (problems.is_shared), ale nie zarządza kontami użytkowników.

ALTER TABLE users ADD COLUMN IF NOT EXISTS is_instructor BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE groups ADD COLUMN IF NOT EXISTS owner_id INTEGER NULL REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE problems ADD COLUMN IF NOT EXISTS owner_id INTEGER NULL REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE problems ADD COLUMN IF NOT EXISTS is_shared BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX IF NOT EXISTS idx_groups_owner_id ON groups (owner_id);
CREATE INDEX IF NOT EXISTS idx_problems_owner_id ON problems (owner_id);

-- Właściciel widzi swoją grupę, także prywatną.
CREATE OR REPLACE FUNCTION can_view_group(gid INTEGER, uid INTEGER) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM groups g
        WHERE g.id = gid
          AND (g.is_public OR g.owner_id = uid OR EXISTS (
              SELECT 1 FROM group_members gm WHERE gm.group_id = gid AND gm.user_id = uid
          ))
    )
$$;

-- Dodatkowo: własne zadania oraz publiczna baza zadań dla ćwiczeniowców.
CREATE OR REPLACE FUNCTION visible_problem_ids(uid INTEGER) RETURNS TABLE (id INTEGER)
LANGUAGE sql STABLE AS $$
    SELECT p.id
    FROM problems p
    WHERE NOT EXISTS (SELECT 1 FROM group_problems gp WHERE gp.problem_id = p.id)
       OR p.owner_id = uid
       OR (p.is_shared AND EXISTS (SELECT 1 FROM users u WHERE u.id = uid AND u.is_instructor))
       OR EXISTS (
           SELECT 1 FROM group_problems gp
           WHERE gp.problem_id = p.id AND can_view_group(gp.group_id, uid)
       )
$$;
