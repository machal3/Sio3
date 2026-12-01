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

CREATE INDEX idx_group_problems_problem_id ON group_problems (problem_id);

-- Finish the current evaluation before making a running submission claimable again.
ALTER TABLE submissions ADD COLUMN rejudge_requested BOOLEAN NOT NULL DEFAULT FALSE;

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
