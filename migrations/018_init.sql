CREATE TABLE users (
    id SERIAL PRIMARY KEY,
    username VARCHAR(64) UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    is_admin BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    is_instructor BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE sessions (
    token_hash BYTEA PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_sessions_user_id ON sessions (user_id);
CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

CREATE TABLE problems (
    id SERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    statement TEXT NOT NULL DEFAULT '',
    time_limit_ms INTEGER NOT NULL DEFAULT 1000
        CHECK (time_limit_ms > 0 AND time_limit_ms <= 30000),
    memory_limit_kb INTEGER NOT NULL DEFAULT 262144
        CHECK (memory_limit_kb >= 4096 AND memory_limit_kb <= 2097152),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    eval_mode TEXT NOT NULL DEFAULT 'cpp_io'
        CHECK (eval_mode IN ('cpp_io', 'c_unit')),
    checker_path TEXT,
    harness_path TEXT,
    starter_code TEXT NOT NULL DEFAULT '',
    max_submissions_per_user INTEGER
        CHECK (max_submissions_per_user IS NULL OR max_submissions_per_user > 0),
    allowed_languages TEXT[],
    owner_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
    is_shared BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE INDEX idx_problems_owner_id ON problems (owner_id);

CREATE TABLE groups (
    id SERIAL PRIMARY KEY,
    slug VARCHAR(128) UNIQUE NOT NULL,
    name VARCHAR(255) NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    is_public BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    allowed_languages TEXT[] NOT NULL DEFAULT ARRAY['cpp20', 'cpp17', 'c17', 'python3']::TEXT[],
    owner_id INTEGER REFERENCES users(id) ON DELETE SET NULL
);

CREATE INDEX idx_groups_owner_id ON groups (owner_id);

CREATE TABLE group_task_categories (
    id SERIAL PRIMARY KEY,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    display_order INTEGER NOT NULL DEFAULT 1,
    UNIQUE (group_id, id)
);

CREATE UNIQUE INDEX group_task_categories_group_name
    ON group_task_categories (group_id, lower(name));
CREATE INDEX idx_group_task_categories_order
    ON group_task_categories (group_id, display_order ASC, id ASC);

CREATE TABLE group_problems (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    display_order INTEGER NOT NULL DEFAULT 0,
    category_id INTEGER NOT NULL,
    due_date DATE,
    PRIMARY KEY (group_id, problem_id),
    CONSTRAINT group_problems_category_fkey
        FOREIGN KEY (group_id, category_id) REFERENCES group_task_categories (group_id, id)
);

CREATE INDEX idx_group_problems_order
    ON group_problems (group_id, display_order ASC, problem_id ASC);
CREATE INDEX idx_group_problems_problem_id ON group_problems (problem_id);

CREATE TABLE group_members (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    added_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (group_id, user_id)
);

CREATE INDEX idx_group_members_user_id ON group_members (user_id);

CREATE TABLE test_groups (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    name TEXT NOT NULL DEFAULT '',
    points INTEGER NOT NULL DEFAULT 0 CHECK (points >= 0 AND points <= 100000),
    UNIQUE (problem_id, number)
);

CREATE TABLE test_cases (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal > 0),
    name TEXT NOT NULL,
    input_path TEXT NOT NULL,
    expected_output_path TEXT NOT NULL,
    is_sample BOOLEAN NOT NULL DEFAULT FALSE,
    group_id BIGINT NOT NULL REFERENCES test_groups(id) ON DELETE CASCADE,
    UNIQUE (problem_id, ordinal)
);

CREATE INDEX idx_test_cases_problem_ordinal ON test_cases (problem_id, ordinal ASC);
CREATE INDEX idx_test_cases_group_id ON test_cases (group_id);

CREATE TABLE submissions (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL CONSTRAINT fk_submissions_problem
        REFERENCES problems(id) ON DELETE CASCADE,
    source_code TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING'
        CHECK (status IN ('PENDING', 'RUNNING', 'OK', 'WA', 'TLE', 'MLE', 'RE', 'CE', 'SE')),
    execution_time_ms INTEGER,
    memory_kb INTEGER,
    compiler_output TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    score INTEGER,
    max_score INTEGER,
    group_id INTEGER REFERENCES groups(id) ON DELETE SET NULL,
    rejudge_requested BOOLEAN NOT NULL DEFAULT FALSE,
    user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
    language TEXT NOT NULL DEFAULT 'cpp20'
);

CREATE INDEX idx_submissions_status_created_at ON submissions (status, created_at DESC);
CREATE INDEX idx_submissions_group_id ON submissions (group_id, id DESC);
CREATE INDEX idx_submissions_user_id ON submissions (user_id, id DESC);
CREATE INDEX idx_submissions_pending_fifo ON submissions (id) WHERE status = 'PENDING';
CREATE INDEX idx_submissions_active_by_user
    ON submissions (user_id, status) WHERE status IN ('PENDING', 'RUNNING');
CREATE INDEX idx_submissions_user_problem_id ON submissions (user_id, problem_id, id DESC);
CREATE INDEX idx_submissions_problem_id ON submissions (problem_id, id);

CREATE TABLE submission_test_results (
    id BIGSERIAL PRIMARY KEY,
    submission_id BIGINT NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
    test_case_id BIGINT NOT NULL REFERENCES test_cases(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    test_name TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('OK', 'WA', 'TLE', 'MLE', 'RE', 'SE')),
    execution_time_ms INTEGER,
    memory_kb INTEGER,
    diagnostic TEXT,
    points INTEGER NOT NULL DEFAULT 0,
    max_points INTEGER NOT NULL DEFAULT 0,
    group_number INTEGER,
    UNIQUE (submission_id, test_case_id)
);

CREATE INDEX idx_submission_test_results_submission_ordinal
    ON submission_test_results (submission_id, ordinal ASC);

CREATE VIEW submission_results AS
SELECT
    id,
    submission_id,
    test_case_id,
    ordinal AS test_order,
    test_name,
    status,
    execution_time_ms AS time_ms,
    memory_kb,
    points,
    max_points,
    diagnostic
FROM submission_test_results;

-- A shared problem is public as long as at least one of its groups is public.
-- Standalone problems retain the visibility they had before groups existed.
CREATE VIEW public_problem_ids AS
SELECT p.id
FROM problems p
WHERE NOT EXISTS (SELECT FROM group_problems gp WHERE gp.problem_id = p.id)
   OR EXISTS (
       SELECT FROM group_problems gp JOIN groups g ON g.id = gp.group_id
       WHERE gp.problem_id = p.id AND g.is_public
   );

-- Ponowna ocena czeka na zakończenie trwającej oceny.
CREATE FUNCTION finish_before_rejudge() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM submission_test_results WHERE submission_id = OLD.id;
    NEW.status := 'PENDING';
    NEW.rejudge_requested := FALSE;
    NEW.execution_time_ms := NULL;
    NEW.memory_kb := NULL;
    NEW.score := NULL;
    NEW.max_score := NULL;
    NEW.compiler_output := NULL;
    RETURN NEW;
END;
$$;

CREATE TRIGGER finish_before_rejudge
BEFORE UPDATE OF status ON submissions
FOR EACH ROW WHEN (OLD.rejudge_requested AND OLD.status = 'RUNNING' AND NEW.status <> 'RUNNING')
EXECUTE FUNCTION finish_before_rejudge();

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

-- Właściciel widzi swoją grupę, także prywatną.
CREATE FUNCTION can_view_group(gid INTEGER, uid INTEGER) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM groups g
        WHERE g.id = gid
          AND (g.is_public OR g.owner_id = uid OR EXISTS (
              SELECT 1 FROM group_members gm WHERE gm.group_id = gid AND gm.user_id = uid
          ))
    )
$$;

-- Zadania widoczne dla danego użytkownika.
CREATE FUNCTION visible_problem_ids(uid INTEGER) RETURNS TABLE (id INTEGER)
LANGUAGE sql STABLE AS $$
    SELECT p.id
    FROM problems p
    WHERE (
              p.owner_id IS NULL
              AND NOT EXISTS (SELECT 1 FROM group_problems gp WHERE gp.problem_id = p.id)
          )
       OR p.owner_id = uid
       OR (p.is_shared AND EXISTS (SELECT 1 FROM users u WHERE u.id = uid AND (u.is_instructor OR u.is_admin)))
       OR EXISTS (
           SELECT 1 FROM group_problems gp
           WHERE gp.problem_id = p.id AND can_view_group(gp.group_id, uid)
       )
$$;

-- Zadania i przypadki testowe dostępne po pierwszym uruchomieniu.
INSERT INTO problems (id, slug, title, statement, time_limit_ms, memory_limit_kb, starter_code)
VALUES (
    1,
    'a-plus-b',
    'Suma dwóch liczb (A + B)',
    'Wczytaj dwie liczby całkowite A oraz B (-2*10^18 <= A, B <= 2*10^18) i wypisz ich sumę A + B.',
    1000,
    262144,
    '#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    long long a, b;
    if (std::cin >> a >> b) {
        std::cout << (a + b) << ''\n'';
    }
    return 0;
}
'
);

INSERT INTO problems (id, slug, title, statement, time_limit_ms, memory_limit_kb, starter_code)
VALUES (
    2,
    'max-podciag',
    'Maksymalna suma podciągu spójnego',
    'Dany jest niepusty ciąg N liczb całkowitych (1 <= N <= 200 000, -10^9 <= A_i <= 10^9). W pierwszym wierszu wejścia znajduje się liczba N, a w drugim N liczb ciągu pooddzielanych spacjami. Wypisz jedną liczbę całkowitą: maksymalną możliwą sumę niepustego spójnego podciągu.',
    1000,
    262144,
    '#include <algorithm>
#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    int n;
    if (!(std::cin >> n)) return 0;

    long long current = 0, best = -4000000000000000000LL;
    for (int i = 0; i < n; ++i) {
        long long x;
        std::cin >> x;
        current = std::max(x, current + x);
        best = std::max(best, current);
    }
    std::cout << best << ''\n'';
    return 0;
}
'
);

INSERT INTO problems (
    id, slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode, checker_path, starter_code
)
VALUES (
    3,
    'rozklad-sumy-testlib',
    'Rozkład na dwa różne składniki (testlib.h)',
    'Dana jest liczba całkowita N (3 <= N <= 10^18). Wypisz dowolne dwie RÓŻNE dodatnie liczby całkowite X oraz Y (X >= 1, Y >= 1, X != Y), takie że X + Y = N. Zadanie ma wiele poprawnych rozwiązań — poprawność pary weryfikuje własna sprawdzaczka oparta o testlib.h.',
    1000,
    262144,
    'cpp_io',
    '3/checker.cpp',
    '#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    long long n;
    if (std::cin >> n) {
        std::cout << 1 << '' '' << (n - 1) << ''\n'';
    }
    return 0;
}
'
);

INSERT INTO problems (
    id, slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode, harness_path, starter_code
)
VALUES (
    4,
    'c-filtr-dodatnich-asan',
    'Filtrowanie tablicy w C (ASan + UBSan + testy jednostkowe)',
    'Zaimplementuj w języku C (bez funkcji main!) funkcję:

int *copy_positive(const int *src, size_t n, size_t *out_len);

Funkcja powinna policzyć elementy ściśle dodatnie (> 0) w tablicy src[0..n-1], zapisać ich liczbę pod *out_len, a następnie:
- jeśli brak elementów dodatnich (lub n == 0): zwrócić NULL,
- w przeciwnym razie: zaalokować przez malloc dokładnie (*out_len * sizeof(int)) bajtów, skopiować dodatnie elementy z zachowaniem kolejności i zwrócić wskaźnik.

Twój kod jest kompilowany z flagami: gcc -O1 -g -std=c17 -fsanitize=address,undefined i linkowany z zestawem testów jednostkowych.',
    1000,
    262144,
    'c_unit',
    '4/harness.c',
    '#include <stddef.h>
#include <stdlib.h>

int *copy_positive(const int *src, size_t n, size_t *out_len) {
    size_t count = 0;
    for (size_t i = 0; i < n; ++i) {
        if (src[i] > 0) {
            ++count;
        }
    }
    *out_len = count;
    if (count == 0) {
        return NULL;
    }

    int *res = (int *)malloc(count * sizeof(int));
    if (!res) {
        return NULL;
    }

    size_t pos = 0;
    for (size_t i = 0; i < n; ++i) {
        if (src[i] > 0) {
            res[pos++] = src[i];
        }
    }
    return res;
}
'
);

SELECT setval(pg_get_serial_sequence('problems', 'id'), (SELECT MAX(id) FROM problems));

WITH initial_tests (problem_id, ordinal, name, input_path, expected_output_path, is_sample) AS (
    VALUES
    (1, 1, '1 (przykład)', '1/1.in', '1/1.out', TRUE),
    (1, 2, '2 (liczby ujemne i zero)', '1/2.in', '1/2.out', FALSE),
    (1, 3, '3 (przepełnienie 32-bit int)', '1/3.in', '1/3.out', FALSE),
    (1, 4, '4 (duże liczby 64-bitowe)', '1/4.in', '1/4.out', FALSE),
    (2, 1, '1 (przykład)', '2/1.in', '2/1.out', TRUE),
    (2, 2, '2 (wszystkie liczby ujemne)', '2/2.in', '2/2.out', FALSE),
    (2, 3, '3 (przepełnienie 32-bit int)', '2/3.in', '2/3.out', FALSE),
    (2, 4, '4 (pojedynczy element)', '2/4.in', '2/4.out', FALSE),
    (3, 1, '1 (przykład N=10)', '3/1.in', '3/1.out', TRUE),
    (3, 2, '2 (najmniejsze N=3)', '3/2.in', '3/2.out', FALSE),
    (3, 3, '3 (parzyste N=100 — pułapka X=Y)', '3/3.in', '3/3.out', FALSE),
    (3, 4, '4 (duże N=10^18)', '3/4.in', '3/4.out', FALSE),
    (4, 1, '1 (tablica mieszana)', '4/1.in', '4/1.out', TRUE),
    (4, 2, '2 (pusta tablica i brak dodatnich)', '4/2.in', '4/2.out', FALSE),
    (4, 3, '3 (dokładne granice bufora — ASan)', '4/3.in', '4/3.out', FALSE),
    (4, 4, '4 (INT_MIN / INT_MAX — UBSan)', '4/4.in', '4/4.out', FALSE)
), initial_test_groups AS (
    INSERT INTO test_groups (problem_id, number, points)
    SELECT problem_id, ordinal, 25
    FROM initial_tests
    ORDER BY problem_id, ordinal
    RETURNING id, problem_id, number
)
INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample, group_id)
SELECT t.problem_id, t.ordinal, t.name, t.input_path, t.expected_output_path, t.is_sample, g.id
FROM initial_tests t
JOIN initial_test_groups g ON g.problem_id = t.problem_id AND g.number = t.ordinal
ORDER BY t.problem_id, t.ordinal;

INSERT INTO groups (slug, name, description)
VALUES (
    'general',
    'Zadania Ogólne',
    'Zbiór podstawowych zadań algorytmicznych i laboratoryjnych dostępnych dla wszystkich.'
);

INSERT INTO group_problems (group_id, problem_id, display_order)
SELECT g.id, p.id, p.id
FROM problems p
CROSS JOIN groups g
WHERE g.slug = 'general';
