use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::PgPool;
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::config::Config;
use crate::models::{
    aggregate_test_outcomes, CompilationOutcome, EvalMode, ProblemLimits, SubmissionStatus,
    TestCaseSpec, TestRunOutcome,
};
use crate::queue::RedisQueue;
use crate::sandbox;

struct ClaimedSubmission {
    id: i64,
    problem_id: i32,
    source_code: String,
}

/// Przywraca zgłoszenia przerwane w stanie `RUNNING` z powrotem do stanu `PENDING`.
pub async fn recover_interrupted_submissions(db: &PgPool) -> Result<i64> {
    let recovered = sqlx::query_scalar!(
        r#"
        WITH reset_rows AS (
            UPDATE submissions
            SET status = $1
            WHERE status = $2
            RETURNING id
        ),
        cleaned_results AS (
            DELETE FROM submission_test_results
            WHERE submission_id IN (SELECT id FROM reset_rows)
        )
        SELECT COUNT(*) AS "count!" FROM reset_rows
        "#,
        SubmissionStatus::Pending.as_str(),
        SubmissionStatus::Running.as_str(),
    )
    .fetch_one(db)
    .await
    .context("Nie udało się odzyskać przerwanych zgłoszeń ze stanu RUNNING")?;

    if recovered > 0 {
        warn!(
            recovered,
            "Odzyskano zgłoszenia przerwane w stanie RUNNING -> przywrócono do PENDING"
        );
    }

    Ok(recovered)
}

/// Główna pętla workera działająca w modelu hybrydowym (Redis `BRPOP` + fallback PostgreSQL).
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

    drain_pending_from_db(&config, &db, &shutdown_rx).await;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if redis_conn.is_none() {
            match queue.connect_worker().await {
                Ok(conn) => {
                    info!("Worker połączył się z kolejką Redis");
                    redis_conn = Some(conn);
                }
                Err(err) => {
                    warn!(
                        error = %err,
                        "Redis niedostępny — przechodzę w tryb awaryjnego odpytywania PostgreSQL co 2 s"
                    );
                    drain_pending_from_db(&config, &db, &shutdown_rx).await;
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
            if let Err(err) = claim_and_judge_by_id(&config, &db, submission_id).await {
                error!(
                    submission_id,
                    error = ?err,
                    "Krytyczny błąd przetwarzania zgłoszenia pobranego z Redisa"
                );
            }
        }

        drain_pending_from_db(&config, &db, &shutdown_rx).await;
    }

    info!(box_id = config.worker_box_id, "Worker zakończył pracę czysto");
}

async fn drain_pending_from_db(
    config: &Config,
    db: &PgPool,
    shutdown_rx: &watch::Receiver<bool>,
) {
    while !*shutdown_rx.borrow() {
        match claim_next_pending_from_db(db).await {
            Ok(Some(sub)) => {
                info!(
                    submission_id = sub.id,
                    "Podjęto oczekujące zgłoszenie bezpośrednio z PostgreSQL (fallback)"
                );
                if let Err(err) = judge_claimed_submission(config, db, sub).await {
                    error!(error = ?err, "Błąd przetwarzania zgłoszenia z fallbacku DB");
                }
            }
            Ok(None) => break,
            Err(err) => {
                error!(error = %err, "Błąd odpytywania zaległych zgłoszeń PENDING w PostgreSQL");
                break;
            }
        }
    }
}

async fn claim_and_judge_by_id(config: &Config, db: &PgPool, submission_id: i64) -> Result<()> {
    let claimed = sqlx::query_as!(
        ClaimedSubmission,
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
        return Ok(());
    };

    judge_claimed_submission(config, db, sub).await
}

async fn claim_next_pending_from_db(db: &PgPool) -> Result<Option<ClaimedSubmission>> {
    let claimed = sqlx::query_as!(
        ClaimedSubmission,
        r#"
        UPDATE submissions
        SET status = $1
        WHERE id = (
            SELECT id
            FROM submissions
            WHERE status = $2
            ORDER BY id ASC
            FOR UPDATE SKIP LOCKED
            LIMIT 1
        )
        RETURNING id, problem_id, source_code
        "#,
        SubmissionStatus::Running.as_str(),
        SubmissionStatus::Pending.as_str(),
    )
    .fetch_optional(db)
    .await?;

    Ok(claimed)
}

async fn judge_claimed_submission(
    config: &Config,
    db: &PgPool,
    sub: ClaimedSubmission,
) -> Result<()> {
    let Some(problem_row) = sqlx::query!(
        r#"
        SELECT time_limit_ms, memory_limit_kb, eval_mode, checker_path, harness_path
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

    let eval_mode = match EvalMode::from_db_str(&problem_row.eval_mode) {
        Ok(m) => m,
        Err(err) => {
            mark_system_error(db, sub.id, &err.to_string()).await?;
            return Ok(());
        }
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

    // Jeśli zadanie korzysta z własnej sprawdzaczki `testlib.h`, przygotowujemy ją wewnątrz isolate (z cachem)
    let compiled_checker = match problem_row.checker_path.as_deref() {
        Some(chk_rel) => match sandbox::get_or_compile_checker(config, chk_rel).await {
            Ok(bin) => Some(bin),
            Err(err) => {
                error!(submission_id = sub.id, error = ?err, "Błąd kompilacji sprawdzaczki testlib.h");
                mark_system_error(
                    db,
                    sub.id,
                    &format!("Błąd przygotowania sprawdzaczki zadania: {err}"),
                )
                .await?;
                return Ok(());
            }
        },
        None => None,
    };

    info!(
        submission_id = sub.id,
        problem_id = sub.problem_id,
        eval_mode = %problem_row.eval_mode,
        custom_checker = compiled_checker.is_some(),
        tests = test_cases.len(),
        box_id = config.worker_box_id,
        "Rozpoczynam sprawdzanie zgłoszenia"
    );

    let (compiled_binary, compiler_output) = match sandbox::compile_submission(
        config,
        eval_mode,
        problem_row.harness_path.as_deref(),
        &sub.source_code,
    )
    .await
    {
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

    let limits = ProblemLimits {
        time_limit_ms: problem_row.time_limit_ms,
        memory_limit_kb: problem_row.memory_limit_kb,
    };

    let mut outcomes: Vec<TestRunOutcome> = Vec::with_capacity(test_cases.len());

    for tc in &test_cases {
        match sandbox::run_single_test(
            config,
            eval_mode,
            &compiled_binary,
            compiled_checker.as_deref(),
            limits,
            tc,
        )
        .await
        {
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
                        memory_kb,
                        diagnostic
                    )
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                    ON CONFLICT (submission_id, test_case_id) DO UPDATE
                    SET status = EXCLUDED.status,
                        execution_time_ms = EXCLUDED.execution_time_ms,
                        memory_kb = EXCLUDED.memory_kb,
                        diagnostic = EXCLUDED.diagnostic
                    "#,
                    sub.id,
                    tc.id,
                    tc.ordinal,
                    tc.name,
                    outcome.status.as_str(),
                    outcome.execution_time_ms,
                    outcome.memory_kb,
                    outcome.diagnostic,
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
                    diagnostic = ?outcome.diagnostic,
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
                        memory_kb,
                        diagnostic
                    )
                    VALUES ($1, $2, $3, $4, $5, NULL, NULL, NULL)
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
