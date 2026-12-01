-- Obsługa wielu języków programowania (domyślne dla grupy + opcjonalne nadpisanie w zadaniu)
ALTER TABLE groups
    ADD COLUMN allowed_languages TEXT[] NOT NULL DEFAULT ARRAY['cpp20', 'cpp17', 'c17', 'python3']::TEXT[];

ALTER TABLE problems
    ADD COLUMN allowed_languages TEXT[];

ALTER TABLE submissions
    ADD COLUMN language TEXT NOT NULL DEFAULT 'cpp20';

UPDATE submissions s
SET language = 'c17'
FROM problems p
WHERE p.id = s.problem_id AND p.eval_mode = 'c_unit';
