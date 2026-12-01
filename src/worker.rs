use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::PgPool;
use tokio::sync::watch;
use tracing::{error, info, warn};

use crate::config::Config;
use crate::models::{
    aggregate_test_outcomes, CompilationOutcome, EvalMode, Language, ProblemLimits,
    SubmissionStatus, TestCaseSpec, TestRunOutcome,
};
use crate::queue::RedisQueue;
use crate::sandbox;
use crate::scoring;

#[derive(sqlx::FromRow)]
struct ClaimedSubmission {
    id: i64,
    problem_id: i32,
    source_code: String,
    language: String,
}

/// Przywraca zgłoszenia przerwane w stanie `RUNNING` z powrotem do stanu `PENDING`.
pub async fn recover_interrupted_submissions(db: &PgPool) -> Result<i64> {
    let recovered = sqlx::query_scalar!(
        r#"
        WITH reset_rows AS (
            UPDATE submissions
            SET status = $1,
                score = NULL,
                max_score = NULL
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

        let Some(conn) = redis_conn.as_mut() else {
            continue;
        };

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
                let submission_id = sub.id;
                info!(
                    submission_id,
                    "Podjęto oczekujące zgłoszenie bezpośrednio z PostgreSQL (fallback)"
                );
                if let Err(err) = judge_claimed_submission(config, db, sub).await {
                    error!(submission_id, error = ?err, "Błąd przetwarzania zgłoszenia z fallbacku DB");
                    let _ = mark_system_error(
                        db,
                        submission_id,
                        &format!("Krytyczny błąd oceny zgłoszenia: {err}"),
                    )
                    .await;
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
    let claimed = sqlx::query_as::<_, ClaimedSubmission>(
        r#"
        UPDATE submissions
        SET status = $2
        WHERE id = $1 AND status = $3
        RETURNING id, problem_id, source_code, language
        "#,
    )
    .bind(submission_id)
    .bind(SubmissionStatus::Running.as_str())
    .bind(SubmissionStatus::Pending.as_str())
    .fetch_optional(db)
    .await?;

    let Some(sub) = claimed else {
        return Ok(());
    };

    if let Err(err) = judge_claimed_submission(config, db, sub).await {
        let _ = mark_system_error(
            db,
            submission_id,
            &format!("Krytyczny błąd oceny zgłoszenia: {err}"),
        )
        .await;
        return Err(err);
    }

    Ok(())
}

async fn claim_next_pending_from_db(db: &PgPool) -> Result<Option<ClaimedSubmission>> {
    let claimed = sqlx::query_as::<_, ClaimedSubmission>(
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
        RETURNING id, problem_id, source_code, language
        "#,
    )
    .bind(SubmissionStatus::Running.as_str())
    .bind(SubmissionStatus::Pending.as_str())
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

    let language = match eval_mode {
        EvalMode::CUnit => Language::C17,
        EvalMode::CppIo => match Language::from_db_str(&sub.language) {
            Ok(l) => l,
            Err(err) => {
                mark_system_error(db, sub.id, &err.to_string()).await?;
                return Ok(());
            }
        },
    };

    let test_cases = sqlx::query_as!(
        TestCaseSpec,
        r#"
        SELECT tc.id, tc.ordinal, tc.name, tc.input_path, tc.expected_output_path,
               tg.points, tg.number AS group_number
        FROM test_cases tc
        JOIN test_groups tg ON tg.id = tc.group_id
        WHERE tc.problem_id = $1
        ORDER BY tc.ordinal ASC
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

    // Każda grupa liczy się raz (testy z tej samej grupy mają te same `points`).
    let max_problem_score: i32 = test_cases
        .iter()
        .map(|tc| (tc.group_number, tc.points))
        .collect::<std::collections::BTreeMap<_, _>>()
        .values()
        .sum();

    // Jeśli zadanie korzysta z własnej sprawdzaczki `testlib.h`, przygotowujemy ją wewnątrz isolate (z cachem)
    let compiled_checker = match problem_row.checker_path.as_deref() {
        Some(chk_rel) => match sandbox::get_or_compile_checker(config, sub.id, chk_rel).await {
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
        max_score = max_problem_score,
        box_id = config.worker_box_id,
        "Rozpoczynam sprawdzanie zgłoszenia"
    );

    let (compiled_binary, compiler_output) = match sandbox::compile_submission(
        config,
        sub.id,
        eval_mode,
        language,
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
                    score = 0,
                    max_score = $4,
                    compiler_output = $3
                WHERE id = $1
                "#,
                sub.id,
                SubmissionStatus::CompilationError.as_str(),
                compiler_output,
                max_problem_score,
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
    let mut scored: Vec<(i32, i32)> = Vec::with_capacity(test_cases.len());
    // Grupy z niezaliczonym testem: ich pozostałe testy pomijamy (grupa i tak ma 0 pkt).
    let mut failed_groups = std::collections::HashSet::new();

    for tc in &test_cases {
        if failed_groups.contains(&tc.group_number) {
            continue;
        }
        match sandbox::run_single_test(
            config,
            sub.id,
            eval_mode,
            language,
            &compiled_binary,
            compiled_checker.as_deref(),
            limits,
            tc,
        )
        .await
        {
            Ok(outcome) => {
                let test_points = scoring::test_points(outcome.status.as_str(), tc.points);
                if outcome.status != SubmissionStatus::Ok {
                    failed_groups.insert(tc.group_number);
                }
                scored.push((tc.group_number, test_points));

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
                        points,
                        max_points,
                        diagnostic,
                        group_number
                    )
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
                    ON CONFLICT (submission_id, test_case_id) DO UPDATE
                    SET status = EXCLUDED.status,
                        execution_time_ms = EXCLUDED.execution_time_ms,
                        memory_kb = EXCLUDED.memory_kb,
                        points = EXCLUDED.points,
                        max_points = EXCLUDED.max_points,
                        diagnostic = EXCLUDED.diagnostic,
                        group_number = EXCLUDED.group_number
                    "#,
                    sub.id,
                    tc.id,
                    tc.ordinal,
                    tc.name,
                    outcome.status.as_str(),
                    outcome.execution_time_ms,
                    outcome.memory_kb,
                    test_points,
                    tc.points,
                    outcome.diagnostic,
                    tc.group_number,
                )
                .execute(db)
                .await?;

                info!(
                    submission_id = sub.id,
                    test_ordinal = tc.ordinal,
                    test_name = %tc.name,
                    verdict = outcome.status.as_str(),
                    points = test_points,
                    max_points = tc.points,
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
                        points,
                        max_points,
                        diagnostic,
                        group_number
                    )
                    VALUES ($1, $2, $3, $4, $5, NULL, NULL, 0, $6, NULL, $7)
                    ON CONFLICT (submission_id, test_case_id) DO UPDATE
                    SET status = EXCLUDED.status,
                        points = 0,
                        max_points = EXCLUDED.max_points,
                        group_number = EXCLUDED.group_number
                    "#,
                    sub.id,
                    tc.id,
                    tc.ordinal,
                    tc.name,
                    SubmissionStatus::SystemError.as_str(),
                    tc.points,
                    tc.group_number,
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
    let earned_score = scoring::total_score(scored);

    sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $2,
            execution_time_ms = $3,
            memory_kb = $4,
            score = $5,
            max_score = $6,
            compiler_output = $7
        WHERE id = $1
        "#,
        sub.id,
        summary.status.as_str(),
        summary.execution_time_ms,
        summary.memory_kb,
        earned_score,
        max_problem_score,
        compiler_output,
    )
    .execute(db)
    .await?;

    info!(
        submission_id = sub.id,
        verdict = summary.status.as_str(),
        score = earned_score,
        max_score = max_problem_score,
        max_time_ms = summary.execution_time_ms,
        max_memory_kb = summary.memory_kb,
        "Zakończono sprawdzanie wszystkich testów zgłoszenia"
    );

    Ok(())
}

async fn mark_system_error(db: &PgPool, submission_id: i64, note: &str) -> Result<()> {
    let safe_note = sandbox::sanitize_for_pg_text(note);
    sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $2,
            compiler_output = $3
        WHERE id = $1
        "#,
        submission_id,
        SubmissionStatus::SystemError.as_str(),
        safe_note,
    )
    .execute(db)
    .await?;
    Ok(())
}
