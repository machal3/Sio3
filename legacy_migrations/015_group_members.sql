-- Członkostwo w grupach: grupa prywatna (is_public = FALSE) i jej zadania są widoczne
-- dla administratorów oraz członków grupy. Migracja idempotentna.

CREATE TABLE IF NOT EXISTS group_members (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    added_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (group_id, user_id)
);

CREATE INDEX IF NOT EXISTS idx_group_members_user_id ON group_members (user_id);

-- Czy użytkownik `uid` (NULL = niezalogowany) widzi grupę `gid` (bez uwzględnienia roli admina).
CREATE OR REPLACE FUNCTION can_view_group(gid INTEGER, uid INTEGER) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM groups g
        WHERE g.id = gid
          AND (g.is_public OR EXISTS (
              SELECT 1 FROM group_members gm WHERE gm.group_id = gid AND gm.user_id = uid
          ))
    )
$$;

-- Zadania widoczne dla użytkownika: bez grupy albo w co najmniej jednej grupie, którą widzi.
-- Następca widoku `public_problem_ids` (który zostaje dla zgodności, ale nie jest już używany).
CREATE OR REPLACE FUNCTION visible_problem_ids(uid INTEGER) RETURNS TABLE (id INTEGER)
LANGUAGE sql STABLE AS $$
    SELECT p.id
    FROM problems p
    WHERE NOT EXISTS (SELECT 1 FROM group_problems gp WHERE gp.problem_id = p.id)
       OR EXISTS (
           SELECT 1 FROM group_problems gp
           WHERE gp.problem_id = p.id AND can_view_group(gp.group_id, uid)
       )
$$;
