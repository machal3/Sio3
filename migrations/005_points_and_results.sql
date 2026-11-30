-- Punktacja przypadków testowych, sumaryczny wynik zgłoszenia oraz widok kompatybilności `submission_results`

ALTER TABLE test_cases
    ADD COLUMN IF NOT EXISTS points INTEGER NOT NULL DEFAULT 0
        CHECK (points >= 0);

-- Przypisanie domyślnej punktacji (4 testy po 25 pkt = 100 pkt na zadanie) dla zadań bez ustawionych punktów
UPDATE test_cases
SET points = 25
WHERE points = 0;

ALTER TABLE submission_test_results
    ADD COLUMN IF NOT EXISTS points INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS max_points INTEGER NOT NULL DEFAULT 0;

UPDATE submission_test_results str
SET max_points = tc.points,
    points = CASE WHEN str.status = 'OK' THEN tc.points ELSE 0 END
FROM test_cases tc
WHERE tc.id = str.test_case_id
  AND str.max_points = 0;

ALTER TABLE submissions
    ADD COLUMN IF NOT EXISTS score INTEGER,
    ADD COLUMN IF NOT EXISTS max_score INTEGER;

UPDATE submissions s
SET score = agg.total_points,
    max_score = agg.total_max_points
FROM (
    SELECT
        submission_id,
        SUM(points)::INTEGER AS total_points,
        SUM(max_points)::INTEGER AS total_max_points
    FROM submission_test_results
    GROUP BY submission_id
) agg
WHERE s.id = agg.submission_id
  AND s.max_score IS NULL;

UPDATE submissions s
SET score = 0,
    max_score = COALESCE(
        (SELECT SUM(tc.points)::INTEGER FROM test_cases tc WHERE tc.problem_id = s.problem_id),
        0
    )
WHERE s.status = 'CE'
  AND s.max_score IS NULL;

CREATE OR REPLACE VIEW submission_results AS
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
