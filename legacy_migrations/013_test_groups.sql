-- Grupy testów (podzadania) w stylu OI: punkty są przypisane do grupy, a nie do pojedynczego testu.
-- Wynik grupy = minimum z wyników jej testów; grupa 0 to zwyczajowo przykłady (0 pkt).
-- Migracja jest idempotentna (bezpieczna przy ponownym uruchomieniu).

CREATE TABLE IF NOT EXISTS test_groups (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL REFERENCES problems(id) ON DELETE CASCADE,
    number INTEGER NOT NULL CHECK (number >= 0),
    name TEXT NOT NULL DEFAULT '',
    points INTEGER NOT NULL DEFAULT 0 CHECK (points >= 0 AND points <= 100000),
    UNIQUE (problem_id, number)
);

ALTER TABLE test_cases
    ADD COLUMN IF NOT EXISTS group_id BIGINT NULL REFERENCES test_groups(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS idx_test_cases_group_id ON test_cases (group_id);

-- Istniejące zadania: każdy test staje się osobną grupą z dotychczasową liczbą punktów,
-- więc wyniki starych zgłoszeń się nie zmieniają.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_schema = current_schema() AND table_name = 'test_cases' AND column_name = 'points'
    ) THEN
        INSERT INTO test_groups (problem_id, number, name, points)
        SELECT tc.problem_id, tc.ordinal, '', tc.points
        FROM test_cases tc
        WHERE tc.group_id IS NULL
        ON CONFLICT (problem_id, number) DO NOTHING;

        UPDATE test_cases tc
        SET group_id = tg.id
        FROM test_groups tg
        WHERE tc.group_id IS NULL
          AND tg.problem_id = tc.problem_id
          AND tg.number = tc.ordinal;

        ALTER TABLE test_cases DROP COLUMN points;
    END IF;
END $$;

ALTER TABLE test_cases ALTER COLUMN group_id SET NOT NULL;

ALTER TABLE submission_test_results
    ADD COLUMN IF NOT EXISTS group_number INTEGER NULL;

UPDATE submission_test_results str
SET group_number = tg.number
FROM test_cases tc
JOIN test_groups tg ON tg.id = tc.group_id
WHERE str.test_case_id = tc.id
  AND str.group_number IS NULL;
