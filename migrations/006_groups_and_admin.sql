-- Grupy zajęciowe / kontesty (przygotowane pod późniejsze tabele `users` oraz `group_members`)

CREATE TABLE IF NOT EXISTS groups (
    id SERIAL PRIMARY KEY,
    slug VARCHAR(128) UNIQUE NOT NULL,
    name VARCHAR(255) NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    is_public BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS group_problems (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    display_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (group_id, problem_id)
);

CREATE INDEX IF NOT EXISTS idx_group_problems_order
    ON group_problems (group_id, display_order ASC, problem_id ASC);

ALTER TABLE submissions
    ADD COLUMN IF NOT EXISTS group_id INTEGER NULL REFERENCES groups(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_submissions_group_id
    ON submissions (group_id, id DESC);

-- Domyślna grupa startowa gromadząca wszystkie istniejące zadania
INSERT INTO groups (slug, name, description, is_public)
VALUES (
    'general',
    'Zadania Ogólne',
    'Zbiór podstawowych zadań algorytmicznych i laboratoryjnych dostępnych dla wszystkich.',
    TRUE
)
ON CONFLICT (slug) DO NOTHING;

INSERT INTO group_problems (group_id, problem_id, display_order)
SELECT g.id, p.id, p.id
FROM problems p
CROSS JOIN groups g
WHERE g.slug = 'general'
ON CONFLICT (group_id, problem_id) DO NOTHING;
