-- Etap 1 (MVP v0.1): Tabela zgłoszeń przesyłanych do sprawdzenia
CREATE TABLE submissions (
    id BIGSERIAL PRIMARY KEY,
    problem_id INTEGER NOT NULL,
    source_code TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING'
        CHECK (status IN ('PENDING', 'RUNNING', 'OK', 'WA', 'TLE', 'MLE', 'RE', 'CE', 'SE')),
    execution_time_ms INTEGER,
    memory_kb INTEGER,
    compiler_output TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_submissions_status_created_at
    ON submissions (status, created_at DESC);
