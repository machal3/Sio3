CREATE TABLE IF NOT EXISTS submissions (
    id SERIAL PRIMARY KEY,
    problem_id INT NOT NULL,
    source_code TEXT NOT NULL,
    status VARCHAR(32) NOT NULL DEFAULT 'QUEUED',
    time_ms INT,
    memory_kb INT,
    compiler_output TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
