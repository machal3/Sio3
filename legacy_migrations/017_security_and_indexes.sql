-- Etap 17: Poprawki bezpieczeństwa widoczności zadań oraz indeksy wydajnościowe kolejki i zapytań

-- 1. Naprawa wycieku prywatnych zadań ćwiczeniowców/administratorów po odpięciu ich od grupy:
--    Warunek `NOT EXISTS (SELECT 1 FROM group_problems ...)` powinien dotyczyć wyłącznie
--    historycznych zadań startowych bez przypisanego właściciela (`owner_id IS NULL`),
--    a nie nowo wgranych prywatnych zadań (`owner_id IS NOT NULL`), które zostały chwilowo odpięte od grupy.
CREATE OR REPLACE FUNCTION visible_problem_ids(uid INTEGER) RETURNS TABLE (id INTEGER)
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

-- 2. Indeksy wydajnościowe dla wielu równoległych workerów, fair-scheduling i widoku grup:

-- Szybkie pobieranie oczekujących zgłoszeń (`PENDING`) w kolejności FIFO i zliczanie głębokości kolejki
CREATE INDEX IF NOT EXISTS idx_submissions_pending_fifo
    ON submissions (id ASC)
    WHERE status = 'PENDING';

-- Szybkie zliczanie aktywnych zgłoszeń użytkownika (`PENDING` / `RUNNING`) dla ochrony anty-floodowej i fair-schedulingu
CREATE INDEX IF NOT EXISTS idx_submissions_active_by_user
    ON submissions (user_id, status)
    WHERE status IN ('PENDING', 'RUNNING');

-- Szybkie podzapytania postępu użytkownika per zadanie w widoku grupy i limitach zgłoszeń
CREATE INDEX IF NOT EXISTS idx_submissions_user_problem_id
    ON submissions (user_id, problem_id, id DESC);

-- Szybki rejudge oraz przeliczanie punktacji (`rescore_problem`) po `problem_id`
CREATE INDEX IF NOT EXISTS idx_submissions_problem_id
    ON submissions (problem_id, id ASC);

-- Szybkie usuwanie wygasłych sesji bez pełnego skanowania tabeli `sessions`
CREATE INDEX IF NOT EXISTS idx_sessions_expires_at
    ON sessions (expires_at);
