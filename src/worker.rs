use std::time::Duration;

use anyhow::Result;
use sqlx::PgPool;
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::config::Config;
use crate::models::{
    aggregate_test_outcomes, CompilationOutcome, ProblemLimits, SubmissionStatus, TestCaseSpec,
    TestRunOutcome,
};
use crate::queue::RedisQueue;
use crate::sandbox;

/// Główna pętla workera sprawdzającego zgłoszenia.
pub async fn run_worker(
    config: Config,
    db: PgPool,
    queue: RedisQueue,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    info!(
        box_id = config.worker_box_id,
        queue = queue.queue_key(),
        "Worker uruchomiony i nasłuchuje kolejki"
    );

    let mut redis_conn = None;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if redis_conn.is_none() {
            match queue.connect_worker().await {
                Ok(conn) => redis_conn = Some(conn),
                Err(err) => {
                    error!(error = %err, "Brak połączenia workera z Redisem — ponawiam za 2 s");
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(2)) => continue,
                        _ = shutdown_rx.changed() => break,
                    }
                }
            }
        }

        let conn = redis_conn.as_mut().expect("połączenie zostało zainicjalizowane");

        let next_id = tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            res = queue.dequeue_blocking(conn, 5) => {
                match res {
                    Ok(maybe_id) => maybe_id,
                    Err(err) => {
                        warn!(error = %err, "Zerwano połączenie `BRPOP` z Redisem — odnawiam połączenie");
                        redis_conn = None;
                        continue;
                    }
                }
            }
        };

        if let Some(submission_id) = next_id {
            if let Err(err) = process_submission(&config, &db, submission_id).await {
                error!(
                    submission_id,
                    error = ?err,
                    "Krytyczny błąd przetwarzania zgłoszenia w workerze"
                );
            }
        }
    }

    info!(box_id = config.worker_box_id, "Worker zakończył pracę czysto");
}

async fn process_submission(config: &Config, db: &PgPool, submission_id: i64) -> Result<()> {
    let claimed = sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $2
        WHERE id = $1 AND status = $3
        RETURNING id, problem_id, source_code
        "#,
        submission_id,
        SubmissionStatus::Running.as_str(),
        SubmissionStatus::Pending.as_str(),
    )
    .fetch_optional(db)
    .await?;

    let Some(sub) = claimed else {
        warn!(
            submission_id,
            "Pominięto zgłoszenie (nie istnieje lub nie ma już statusu PENDING)"
        );
        return Ok(());
    };

    let Some(problem_row) = sqlx::query!(
        r#"
        SELECT time_limit_ms, memory_limit_kb
        FROM problems
        WHERE id = $1
        "#,
        sub.problem_id
    )
    .fetch_optional(db)
    .await?
    else {
        mark_system_error(db, sub.id, "Zadanie przypisane do zgłoszenia nie istnieje").await?;
        return Ok(());
    };

    let test_cases = sqlx::query_as!(
        TestCaseSpec,
        r#"
        SELECT id, ordinal, name, input_path, expected_output_path
        FROM test_cases
        WHERE problem_id = $1
        ORDER BY ordinal ASC
        "#,
        sub.problem_id
    )
    .fetch_all(db)
    .await?;

    if test_cases.is_empty() {
        mark_system_error(
            db,
            sub.id,
            "Zadanie nie posiada skonfigurowanych przypadków testowych w tabeli `test_cases`",
        )
        .await?;
        return Ok(());
    }

    info!(
        submission_id = sub.id,
        problem_id = sub.problem_id,
        tests = test_cases.len(),
        box_id = config.worker_box_id,
        "Rozpoczynam sprawdzanie zgłoszenia"
    );

    // 1. Kompilujemy kod źródłowy JEDEN RAZ dla wszystkich testów zadania
    let (compiled_binary, compiler_output) =
        match sandbox::compile_cpp(config, &sub.source_code).await {
            Ok(CompilationOutcome::Success {
                binary,
                compiler_output,
            }) => (binary, compiler_output),
            Ok(CompilationOutcome::CompilationError { compiler_output }) => {
                sqlx::query!(
                    r#"
                    UPDATE submissions
                    SET status = $2,
                        execution_time_ms = NULL,
                        memory_kb = NULL,
                        compiler_output = $3
                    WHERE id = $1
                    "#,
                    sub.id,
                    SubmissionStatus::CompilationError.as_str(),
                    compiler_output,
                )
                .execute(db)
                .await?;

                info!(submission_id = sub.id, verdict = "CE", "Błąd kompilacji zgłoszenia");
                return Ok(());
            }
            Err(err) => {
                error!(submission_id = sub.id, error = ?err, "Błąd wewnętrzny podczas kompilacji");
                mark_system_error(
                    db,
                    sub.id,
                    &format!("Błąd wewnętrzny podczas kompilacji: {err}"),
                )
                .await?;
                return Ok(());
            }
        };

    // 2. Wykonujemy kolejno wszystkie przypadki testowe, zapisując wynik każdego testu na bieżąco
    let limits = ProblemLimits {
        time_limit_ms: problem_row.time_limit_ms,
        memory_limit_kb: problem_row.memory_limit_kb,
    };

    let mut outcomes: Vec<TestRunOutcome> = Vec::with_capacity(test_cases.len());

    for tc in &test_cases {
        match sandbox::run_single_test(config, &compiled_binary, limits, tc).await {
            Ok(outcome) => {
                sqlx::query!(
                    r#"
                    INSERT INTO submission_test_results (
                        submission_id,
                        test_case_id,
                        ordinal,
                        test_name,
                        status,
                        execution_time_ms,
                        memory_kb
                    )
                    VALUES ($1, $2, $3, $4, $5, $6, $7)
                    ON CONFLICT (submission_id, test_case_id) DO UPDATE
                    SET status = EXCLUDED.status,
                        execution_time_ms = EXCLUDED.execution_time_ms,
                        memory_kb = EXCLUDED.memory_kb
                    "#,
                    sub.id,
                    tc.id,
                    tc.ordinal,
                    tc.name,
                    outcome.status.as_str(),
                    outcome.execution_time_ms,
                    outcome.memory_kb,
                )
                .execute(db)
                .await?;

                info!(
                    submission_id = sub.id,
                    test_ordinal = tc.ordinal,
                    test_name = %tc.name,
                    verdict = outcome.status.as_str(),
                    time_ms = outcome.execution_time_ms,
                    memory_kb = outcome.memory_kb,
                    "Zakończono pojedynczy test"
                );

                outcomes.push(outcome);
            }
            Err(err) => {
                error!(
                    submission_id = sub.id,
                    test_ordinal = tc.ordinal,
                    error = ?err,
                    "Błąd wewnętrzny sędziego (SE) na teście"
                );

                sqlx::query!(
                    r#"
                    INSERT INTO submission_test_results (
                        submission_id,
                        test_case_id,
                        ordinal,
                        test_name,
                        status,
                        execution_time_ms,
                        memory_kb
                    )
                    VALUES ($1, $2, $3, $4, $5, NULL, NULL)
                    ON CONFLICT (submission_id, test_case_id) DO UPDATE
                    SET status = EXCLUDED.status
                    "#,
                    sub.id,
                    tc.id,
                    tc.ordinal,
                    tc.name,
                    SubmissionStatus::SystemError.as_str(),
                )
                .execute(db)
                .await?;

                mark_system_error(
                    db,
                    sub.id,
                    &format!("Błąd wewnętrzny na teście '{}': {err}", tc.name),
                )
                .await?;
                return Ok(());
            }
        }
    }

    // 3. Wyznaczamy i zapisujemy zagregowany werdykt całego zgłoszenia
    let summary = aggregate_test_outcomes(&outcomes);

    sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $2,
            execution_time_ms = $3,
            memory_kb = $4,
            compiler_output = $5
        WHERE id = $1
        "#,
        sub.id,
        summary.status.as_str(),
        summary.execution_time_ms,
        summary.memory_kb,
        compiler_output,
    )
    .execute(db)
    .await?;

    info!(
        submission_id = sub.id,
        verdict = summary.status.as_str(),
        max_time_ms = summary.execution_time_ms,
        max_memory_kb = summary.memory_kb,
        "Zakończono sprawdzanie wszystkich testów zgłoszenia"
    );

    Ok(())
}

async fn mark_system_error(db: &PgPool, submission_id: i64, note: &str) -> Result<()> {
    sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $2,
            compiler_output = $3
        WHERE id = $1
        "#,
        submission_id,
        SubmissionStatus::SystemError.as_str(),
        note,
    )
    .execute(db)
    .await?;
    Ok(())
}
