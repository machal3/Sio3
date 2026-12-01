-- Etap 2 (v0.2): Zadania, przypadki testowe (`test_cases`) oraz wyniki cząstkowe per test

CREATE TABLE problems (
    id SERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    statement TEXT NOT NULL DEFAULT '',
    time_limit_ms INTEGER NOT NULL DEFAULT 1000
        CHECK (time_limit_ms > 0 AND time_limit_ms <= 30000),
    memory_limit_kb INTEGER NOT NULL DEFAULT 262144
        CHECK (memory_limit_kb >= 4096 AND memory_limit_kb <= 2097152),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Zadanie startowe nr 1 (A + B) z limitem 1.0 s i 256 MiB
INSERT INTO problems (id, slug, title, statement, time_limit_ms, memory_limit_kb)
VALUES (
    1,
    'a-plus-b',
    'Suma dwóch liczb (A + B)',
    'Wczytaj dwie liczby całkowite A oraz B (-2*10^18 <= A, B <= 2*10^18) i wypisz ich sumę A + B.',
    1000,
    262144
);

SELECT setval(
    pg_get_serial_sequence('problems', 'id'),
    COALESCE((SELECT MAX(id) FROM problems), 1)
);

ALTER TABLE submissions
    ADD CONSTRAINT fk_submissions_problem
    FOREIGN KEY (problem_id) REFERENCES problems(id) ON DELETE CASCADE;

-- Tabela przypadków testowych przypisanych do zadania (ścieżki względem katalogu `PROBLEMS_DIR`)
CREATE TABLE test_cases (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal > 0),
    name TEXT NOT NULL,
    input_path TEXT NOT NULL,
    expected_output_path TEXT NOT NULL,
    is_sample BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (problem_id, ordinal)
);

CREATE INDEX idx_test_cases_problem_ordinal
    ON test_cases (problem_id, ordinal ASC);

-- Tabela werdyktów cząstkowych — osobny rekord dla każdego wykonanego testu w zgłoszeniu
CREATE TABLE submission_test_results (
    id BIGSERIAL PRIMARY KEY,
    submission_id BIGINT NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
    test_case_id BIGINT NOT NULL REFERENCES test_cases(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    test_name TEXT NOT NULL,
    status TEXT NOT NULL
        CHECK (status IN ('OK', 'WA', 'TLE', 'MLE', 'RE', 'SE')),
    execution_time_ms INTEGER,
    memory_kb INTEGER,
    UNIQUE (submission_id, test_case_id)
);

CREATE INDEX idx_submission_test_results_submission_ordinal
    ON submission_test_results (submission_id, ordinal ASC);

-- Zestaw 4 testów dla zadania 1
INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample)
VALUES
    (1, 1, '1 (przykład)', '1/1.in', '1/1.out', TRUE),
    (1, 2, '2 (liczby ujemne i zero)', '1/2.in', '1/2.out', FALSE),
    (1, 3, '3 (przepełnienie 32-bit int)', '1/3.in', '1/3.out', FALSE),
    (1, 4, '4 (duże liczby 64-bitowe)', '1/4.in', '1/4.out', FALSE);
