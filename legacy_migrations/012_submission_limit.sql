-- Limit zgłoszeń na osobę dla zadania (NULL = bez limitu). Nie dotyczy administratorów.
ALTER TABLE problems
    ADD COLUMN IF NOT EXISTS max_submissions_per_user INTEGER NULL
    CHECK (max_submissions_per_user IS NULL OR max_submissions_per_user > 0);
