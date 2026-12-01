use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use sqlx::PgPool;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tracing::{debug, error, info, warn};

use crate::config::Config;
use crate::models::{
    aggregate_test_outcomes, CompilationOutcome, EvalMode, Language, ProblemLimits,
    SubmissionStatus, TestCaseSpec, TestRunOutcome,
};
use crate::queue::RedisQueue;
use crate::sandbox::{self, PreparedSubmission};
use crate::scoring;

/// Współdzielone metryki elastycznej puli workerów prezentowane m.in. w `/api/health`.
#[derive(Clone, Debug)]
pub struct WorkerMetrics {
    inner: Arc<WorkerMetricsInner>,
}

#[derive(Debug)]
struct WorkerMetricsInner {
    active_workers: AtomicUsize,
    busy_workers: AtomicUsize,
    min_workers: usize,
    max_workers: usize,
}

impl WorkerMetrics {
    pub fn new(min_workers: usize, max_workers: usize) -> Self {
        Self {
            inner: Arc::new(WorkerMetricsInner {
                active_workers: AtomicUsize::new(0),
                busy_workers: AtomicUsize::new(0),
                min_workers,
                max_workers,
            }),
        }
    }

    pub fn active_workers(&self) -> usize {
        self.inner.active_workers.load(Ordering::Acquire)
    }

    pub fn busy_workers(&self) -> usize {
        self.inner.busy_workers.load(Ordering::Acquire)
    }

    pub fn min_workers(&self) -> usize {
        self.inner.min_workers
    }

    pub fn max_workers(&self) -> usize {
        self.inner.max_workers
    }
}

/// Strażnik stanu zajętości pojedynczego workera (RAII — odporny na błędy i anulowanie).
struct BusyWorkerGuard {
    metrics: WorkerMetrics,
}

impl BusyWorkerGuard {
    fn enter(metrics: &WorkerMetrics) -> Self {
        metrics.inner.busy_workers.fetch_add(1, Ordering::AcqRel);
        Self {
            metrics: metrics.clone(),
        }
    }
}

impl Drop for BusyWorkerGuard {
    fn drop(&mut self) {
        self.metrics.inner.busy_workers.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Pula unikalnych identyfikatorów `box_id` piaskownicy `isolate`.
/// Gwarantuje, że żadne dwa równoległe workery nigdy nie współdzielą tego samego `box_id` ani UID.
#[derive(Clone)]
struct BoxIdPool {
    available: Arc<Mutex<VecDeque<u32>>>,
    metrics: WorkerMetrics,
}

struct BoxLease {
    box_id: u32,
    pool: BoxIdPool,
}

impl BoxIdPool {
    fn new(start_box_id: u32, max_workers: usize, metrics: WorkerMetrics) -> Self {
        let mut deque = VecDeque::with_capacity(max_workers);
        for offset in 0..(max_workers as u32) {
            deque.push_back(start_box_id + offset);
        }
        Self {
            available: Arc::new(Mutex::new(deque)),
            metrics,
        }
    }

    fn try_acquire(&self) -> Option<BoxLease> {
        let mut guard = self.available.lock().unwrap_or_else(|e| e.into_inner());
        let box_id = guard.pop_front()?;
        self.metrics
            .inner
            .active_workers
            .fetch_add(1, Ordering::AcqRel);
        Some(BoxLease {
            box_id,
            pool: self.clone(),
        })
    }
}

impl Drop for BoxLease {
    fn drop(&mut self) {
        self.pool
            .metrics
            .inner
            .active_workers
            .fetch_sub(1, Ordering::AcqRel);
        let mut guard = self
            .pool
            .available
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.push_back(self.box_id);
    }
}

#[derive(Clone, Copy)]
enum WorkerMode {
    /// Stały worker bazowy — działa przez cały czas życia serwera.
    Permanent,
    /// Elastyczny worker powoływany przy spiętrzeniu kolejki i wygaszany po okresie bezczynności.
    Dynamic { idle_timeout: Duration },
}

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

/// Uruchamia elastyczną pulę workerów zarządzaną przez autoskaler:
/// - na starcie powołuje `config.worker_min_count` stałych workerów,
/// - w razie wzrostu kolejki (nowe zgłoszenia / rejudge) automatycznie dokłada kolejne workery
///   aż do `config.worker_max_count`,
/// - po opróżnieniu kolejki nadmiarowe workery wygaszają się po `config.worker_idle_timeout_secs`.
pub async fn run_worker_pool(
    config: Config,
    db: PgPool,
    queue: RedisQueue,
    metrics: WorkerMetrics,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let box_pool = BoxIdPool::new(
        config.worker_box_id,
        config.worker_max_count,
        metrics.clone(),
    );
    let notifier = queue.work_notifier();
    let mut workers: JoinSet<()> = JoinSet::new();

    info!(
        min_workers = config.worker_min_count,
        max_workers = config.worker_max_count,
        base_box_id = config.worker_box_id,
        idle_timeout_secs = config.worker_idle_timeout_secs,
        "Uruchamiam elastyczną pulę workerów pw-judge"
    );

    // 1. Uruchomienie puli bazowej (`worker_min_count`)
    for _ in 0..config.worker_min_count {
        if let Some(lease) = box_pool.try_acquire() {
            workers.spawn(run_single_worker(
                config.clone(),
                db.clone(),
                queue.clone(),
                metrics.clone(),
                lease,
                WorkerMode::Permanent,
                shutdown_rx.clone(),
            ));
        }
    }

    // 2. Pętla autoskalera monitorująca obciążenie w czasie rzeczywistym
    let mut ticker = tokio::time::interval(Duration::from_millis(1500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        // Odbieramy zakończone workery dynamiczne
        while let Some(joined) = workers.try_join_next() {
            if let Err(err) = joined {
                error!(error = %err, "Zadanie workera zakończyło się nieoczekiwanym błędem (panic/abort)");
            }
        }

        // Odtwarzamy pulę bazową, gdyby którykolwiek stały worker niespodziewanie się zakończył
        while metrics.active_workers() < config.worker_min_count && !*shutdown_rx.borrow() {
            let Some(lease) = box_pool.try_acquire() else {
                break;
            };
            workers.spawn(run_single_worker(
                config.clone(),
                db.clone(),
                queue.clone(),
                metrics.clone(),
                lease,
                WorkerMode::Permanent,
                shutdown_rx.clone(),
            ));
        }

        // Obliczamy zapotrzebowanie na dodatkowe workery
        let active = metrics.active_workers();
        if active < config.worker_max_count {
            let pending = estimate_pending_backlog(&db, &queue).await;
            let busy = metrics.busy_workers();
            let idle = active.saturating_sub(busy);

            if pending > idle {
                let needed = (pending - idle).min(config.worker_max_count - active);
                let mut spawned = 0usize;
                for _ in 0..needed {
                    let Some(lease) = box_pool.try_acquire() else {
                        break;
                    };
                    workers.spawn(run_single_worker(
                        config.clone(),
                        db.clone(),
                        queue.clone(),
                        metrics.clone(),
                        lease,
                        WorkerMode::Dynamic {
                            idle_timeout: Duration::from_secs(config.worker_idle_timeout_secs),
                        },
                        shutdown_rx.clone(),
                    ));
                    spawned += 1;
                }
                if spawned > 0 {
                    info!(
                        spawned,
                        active_workers = metrics.active_workers(),
                        busy_workers = busy,
                        pending_backlog = pending,
                        max_workers = config.worker_max_count,
                        "Autoskaler uruchomił dodatkowe workery pod zwiększone obciążenie"
                    );
                }
            }
        }

        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            Some(joined) = workers.join_next(), if !workers.is_empty() => {
                if let Err(err) = joined {
                    error!(error = %err, "Zadanie workera zakończyło się błędem");
                }
            }
            _ = notifier.notified() => {}
            _ = ticker.tick() => {}
        }
    }

    info!(
        active_workers = metrics.active_workers(),
        "Zamykanie puli workerów — oczekiwanie na bezpieczne dokończenie zadań..."
    );
    while let Some(joined) = workers.join_next().await {
        if let Err(err) = joined {
            error!(error = %err, "Błąd podczas zamykania zadania workera");
        }
    }
    info!("Elastyczna pula workerów zakończyła pracę czysto");
}

async fn estimate_pending_backlog(db: &PgPool, queue: &RedisQueue) -> usize {
    let redis_len = queue.queue_len().await.unwrap_or(0);
    let db_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM submissions WHERE status = 'PENDING'",
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);
    redis_len.max(db_pending.max(0) as usize)
}

/// Pętla pojedynczego workera przypisanego do wyłącznego `box_lease.box_id`.
async fn run_single_worker(
    config: Config,
    db: PgPool,
    queue: RedisQueue,
    metrics: WorkerMetrics,
    box_lease: BoxLease,
    mode: WorkerMode,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let box_id = box_lease.box_id;
    let is_dynamic = matches!(mode, WorkerMode::Dynamic { .. });
    let notifier = queue.work_notifier();

    info!(
        box_id,
        dynamic = is_dynamic,
        queue = queue.queue_key(),
        "Worker uruchomiony i gotowy do pracy"
    );

    let mut redis_conn = None;
    let mut last_active = Instant::now();

    if drain_pending_from_db(&config, box_id, &db, &queue, &metrics, &shutdown_rx).await > 0 {
        last_active = Instant::now();
    }

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if let WorkerMode::Dynamic { idle_timeout } = mode {
            if last_active.elapsed() >= idle_timeout {
                info!(
                    box_id,
                    idle_secs = idle_timeout.as_secs(),
                    "Dynamiczny worker wygaszony po okresie bezczynności"
                );
                break;
            }
        }

        if redis_conn.is_none() {
            match queue.connect_worker().await {
                Ok(conn) => {
                    debug!(box_id, "Worker połączył się z kolejką Redis");
                    redis_conn = Some(conn);
                }
                Err(err) => {
                    warn!(
                        box_id,
                        error = %err,
                        "Redis niedostępny — worker przechodzi w tryb odpytywania PostgreSQL"
                    );
                    if drain_pending_from_db(&config, box_id, &db, &queue, &metrics, &shutdown_rx)
                        .await
                        > 0
                    {
                        last_active = Instant::now();
                        continue;
                    }
                    tokio::select! {
                        _ = notifier.notified() => continue,
                        _ = tokio::time::sleep(Duration::from_secs(2)) => continue,
                        _ = shutdown_rx.changed() => break,
                    }
                }
            }
        }

        let Some(conn) = redis_conn.as_mut() else {
            continue;
        };

        let brpop_wait_secs = match mode {
            WorkerMode::Permanent => 4,
            WorkerMode::Dynamic { idle_timeout } => {
                let remaining = idle_timeout.saturating_sub(last_active.elapsed());
                remaining.as_secs().clamp(1, 3)
            }
        };

        let next_id = tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            res = queue.dequeue_blocking(conn, brpop_wait_secs) => {
                match res {
                    Ok(maybe_id) => maybe_id,
                    Err(err) => {
                        warn!(box_id, error = %err, "Zerwano połączenie `BRPOP` z Redisem — odnawiam połączenie");
                        redis_conn = None;
                        continue;
                    }
                }
            }
        };

        if let Some(submission_id) = next_id {
            match claim_and_judge_by_id(&config, box_id, &db, &queue, &metrics, submission_id).await
            {
                Ok(true) => {
                    last_active = Instant::now();
                }
                Ok(false) => {}
                Err(err) => {
                    last_active = Instant::now();
                    error!(
                        box_id,
                        submission_id,
                        error = ?err,
                        "Krytyczny błąd przetwarzania zgłoszenia pobranego z Redisa"
                    );
                }
            }
        }

        if drain_pending_from_db(&config, box_id, &db, &queue, &metrics, &shutdown_rx).await > 0 {
            last_active = Instant::now();
        }
    }

    debug!(box_id, dynamic = is_dynamic, "Worker zakończył pracę czysto");
}

async fn drain_pending_from_db(
    config: &Config,
    box_id: u32,
    db: &PgPool,
    queue: &RedisQueue,
    metrics: &WorkerMetrics,
    shutdown_rx: &watch::Receiver<bool>,
) -> usize {
    let mut processed = 0usize;
    while !*shutdown_rx.borrow() {
        match claim_next_pending_from_db(db).await {
            Ok(Some(sub)) => {
                processed += 1;
                let _busy = BusyWorkerGuard::enter(metrics);
                let submission_id = sub.id;
                info!(
                    box_id,
                    submission_id,
                    "Podjęto oczekujące zgłoszenie bezpośrednio z PostgreSQL"
                );
                if let Err(err) = judge_claimed_submission(config, box_id, db, queue, sub).await {
                    error!(
                        box_id,
                        submission_id,
                        error = ?err,
                        "Błąd przetwarzania zgłoszenia z PostgreSQL"
                    );
                    let _ = mark_system_error(
                        db,
                        queue,
                        submission_id,
                        &format!("Krytyczny błąd oceny zgłoszenia: {err}"),
                    )
                    .await;
                }
            }
            Ok(None) => break,
            Err(err) => {
                error!(box_id, error = %err, "Błąd odpytywania zaległych zgłoszeń PENDING w PostgreSQL");
                break;
            }
        }
    }
    processed
}

async fn claim_and_judge_by_id(
    config: &Config,
    box_id: u32,
    db: &PgPool,
    queue: &RedisQueue,
    metrics: &WorkerMetrics,
    submission_id: i64,
) -> Result<bool> {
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
        return Ok(false);
    };

    let _busy = BusyWorkerGuard::enter(metrics);
    if let Err(err) = judge_claimed_submission(config, box_id, db, queue, sub).await {
        let _ = mark_system_error(
            db,
            queue,
            submission_id,
            &format!("Krytyczny błąd oceny zgłoszenia: {err}"),
        )
        .await;
        return Err(err);
    }

    Ok(true)
}

/// Pobiera następne oczekujące zgłoszenie z uwzględnieniem sprawiedliwego szeregowania (Fair Scheduling):
/// pierwszeństwo mają użytkownicy z mniejszą liczbą aktualnie uruchomionych (`RUNNING`) zgłoszeń,
/// a w ramach remisu obowiązuje kolejność FIFO (`id ASC`).
async fn claim_next_pending_from_db(db: &PgPool) -> Result<Option<ClaimedSubmission>> {
    let claimed = sqlx::query_as::<_, ClaimedSubmission>(
        r#"
        UPDATE submissions
        SET status = $1
        WHERE id = (
            SELECT s.id
            FROM submissions s
            WHERE s.status = $2
            ORDER BY (
                SELECT COUNT(*)
                FROM submissions r
                WHERE r.user_id IS NOT DISTINCT FROM s.user_id
                  AND r.status = $1
            ) ASC,
            s.id ASC
            FOR UPDATE OF s SKIP LOCKED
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
    box_id: u32,
    db: &PgPool,
    queue: &RedisQueue,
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
        mark_system_error(db, queue, sub.id, "Zadanie przypisane do zgłoszenia nie istnieje")
            .await?;
        return Ok(());
    };

    let eval_mode = match EvalMode::from_db_str(&problem_row.eval_mode) {
        Ok(m) => m,
        Err(err) => {
            mark_system_error(db, queue, sub.id, &err.to_string()).await?;
            return Ok(());
        }
    };

    let language = match eval_mode {
        EvalMode::CUnit => Language::C17,
        EvalMode::CppIo => match Language::from_db_str(&sub.language) {
            Ok(l) => l,
            Err(err) => {
                mark_system_error(db, queue, sub.id, &err.to_string()).await?;
                return Ok(());
            }
        },
    };

    let test_cases = sqlx::query_as!(
        TestCaseSpec,
        r#"
        SELECT tc.id, tc.is_sample, tc.ordinal, tc.name, tc.input_path, tc.expected_output_path,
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
            queue,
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
        Some(chk_rel) => match sandbox::get_or_compile_checker(config, box_id, sub.id, chk_rel).await
        {
            Ok(path) => Some(path),
            Err(err) => {
                error!(box_id, submission_id = sub.id, error = ?err, "Błąd kompilacji sprawdzaczki testlib.h");
                mark_system_error(
                    db,
                    queue,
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
        box_id,
        "Rozpoczynam sprawdzanie zgłoszenia"
    );

    let (compiled_binary, compiler_output) = match sandbox::compile_submission(
        config,
        box_id,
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
            let final_status: Option<String> = sqlx::query_scalar(
                r#"
                UPDATE submissions
                SET status = $2,
                    execution_time_ms = NULL,
                    memory_kb = NULL,
                    score = 0,
                    max_score = $4,
                    compiler_output = $3
                WHERE id = $1
                RETURNING status
                "#,
            )
            .bind(sub.id)
            .bind(SubmissionStatus::CompilationError.as_str())
            .bind(compiler_output)
            .bind(max_problem_score)
            .fetch_optional(db)
            .await?;

            reenqueue_if_rejudge_triggered(queue, sub.id, final_status.as_deref()).await;

            info!(box_id, submission_id = sub.id, verdict = "CE", "Błąd kompilacji zgłoszenia");
            return Ok(());
        }
        Err(err) => {
            error!(box_id, submission_id = sub.id, error = ?err, "Błąd wewnętrzny podczas kompilacji");
            mark_system_error(
                db,
                queue,
                sub.id,
                &format!("Błąd wewnętrzny podczas kompilacji: {err}"),
            )
            .await?;
            return Ok(());
        }
    };

    // Jednokrotne przygotowanie katalogu uruchomieniowego montowanego read-only we wszystkich testach
    let prepared = PreparedSubmission::create(sub.id, eval_mode, language, &compiled_binary).await?;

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
            box_id,
            sub.id,
            eval_mode,
            &prepared,
            compiled_checker.as_deref().map(|p| p.as_path()),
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
                    box_id,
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
                    box_id,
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
                    queue,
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

    let final_status: Option<String> = sqlx::query_scalar(
        r#"
        UPDATE submissions
        SET status = $2,
            execution_time_ms = $3,
            memory_kb = $4,
            score = $5,
            max_score = $6,
            compiler_output = $7
        WHERE id = $1
        RETURNING status
        "#,
    )
    .bind(sub.id)
    .bind(summary.status.as_str())
    .bind(summary.execution_time_ms)
    .bind(summary.memory_kb)
    .bind(earned_score)
    .bind(max_problem_score)
    .bind(compiler_output)
    .fetch_optional(db)
    .await?;

    reenqueue_if_rejudge_triggered(queue, sub.id, final_status.as_deref()).await;

    info!(
        box_id,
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

/// Jeśli podczas oceny zgłoszenia administrator wywołał `Rejudge`, wyzwalacz SQL `finish_before_rejudge`
/// automatycznie przywrócił wiersz do stanu `PENDING` — dorzucamy go z powrotem na kolejkę Redis.
async fn reenqueue_if_rejudge_triggered(
    queue: &RedisQueue,
    submission_id: i64,
    returned_status: Option<&str>,
) {
    if returned_status == Some(SubmissionStatus::Pending.as_str()) {
        if let Err(err) = queue.enqueue(submission_id).await {
            warn!(
                submission_id,
                error = %err,
                "Nie udało się ponownie zakolejkować zgłoszenia po rejudge w Redisie — podejmie je fallback PostgreSQL"
            );
        }
    }
}

async fn mark_system_error(
    db: &PgPool,
    queue: &RedisQueue,
    submission_id: i64,
    note: &str,
) -> Result<()> {
    let safe_note = sandbox::sanitize_for_pg_text(note);
    let final_status: Option<String> = sqlx::query_scalar(
        r#"
        UPDATE submissions
        SET status = $2,
            compiler_output = $3
        WHERE id = $1
        RETURNING status
        "#,
    )
    .bind(submission_id)
    .bind(SubmissionStatus::SystemError.as_str())
    .bind(safe_note)
    .fetch_optional(db)
    .await?;
    reenqueue_if_rejudge_triggered(queue, submission_id, final_status.as_deref()).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_id_pool_assigns_unique_ids_and_recovers_on_drop() {
        let metrics = WorkerMetrics::new(1, 3);
        let pool = BoxIdPool::new(10, 3, metrics.clone());

        let l1 = pool.try_acquire().unwrap();
        let l2 = pool.try_acquire().unwrap();
        let l3 = pool.try_acquire().unwrap();
        assert!(pool.try_acquire().is_none());

        assert_eq!((l1.box_id, l2.box_id, l3.box_id), (10, 11, 12));
        assert_eq!(metrics.active_workers(), 3);

        drop(l2);
        assert_eq!(metrics.active_workers(), 2);

        let l4 = pool.try_acquire().unwrap();
        assert_eq!(l4.box_id, 11);
        assert_eq!(metrics.active_workers(), 3);
    }

    #[tokio::test]
    async fn elastic_worker_pool_scales_up_evaluates_all_modes_and_scales_down() {
        use sqlx::postgres::PgPoolOptions;
        use sqlx::Connection;
        use std::path::PathBuf;

        dotenvy::dotenv().ok();
        let isolate_bin = PathBuf::from(
            std::env::var("ISOLATE_BIN").unwrap_or_else(|_| "/usr/local/bin/isolate".into()),
        );
        if !isolate_bin.exists() {
            return;
        }
        let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL wymagane do testu puli");
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/".into());
        let schema_name = format!("pw_judge_test_pool_{}", std::process::id());
        let queue_key = format!("pw_judge:test_pool_queue_{}", std::process::id());

        {
            let mut setup = sqlx::PgConnection::connect(&db_url).await.unwrap();
            sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema_name} CASCADE"))
                .execute(&mut setup)
                .await
                .unwrap();
            sqlx::query(&format!("CREATE SCHEMA {schema_name}"))
                .execute(&mut setup)
                .await
                .unwrap();
        }

        let sc = schema_name.clone();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .after_connect(move |conn, _| {
                let s = sc.clone();
                Box::pin(async move {
                    sqlx::query(&format!("SET search_path TO {s}"))
                        .execute(conn)
                        .await?;
                    Ok(())
                })
            })
            .connect(&db_url)
            .await
            .unwrap();

        crate::db::init_and_migrate(&pool).await.unwrap();

        let cfg = Config {
            database_url: db_url.clone(),
            redis_url: redis_url.clone(),
            redis_queue_key: queue_key.clone(),
            listen_addr: "127.0.0.1:0".into(),
            isolate_bin,
            problems_dir: PathBuf::from("./problems"),
            include_dir: PathBuf::from("./include"),
            frontend_dist_dir: PathBuf::from("./frontend/dist"),
            worker_box_id: 610,
            worker_min_count: 1,
            worker_max_count: 3,
            worker_idle_timeout_secs: 2,
            db_max_connections: 8,
            max_active_submissions_per_user: 4,
            cookie_secure: false,
            compile_time_limit_sec: 10.0,
            compile_wall_time_limit_sec: 15.0,
            compile_cg_mem_kb: 524_288,
            compile_max_processes: 16,
            compile_fsize_kb: 65_536,
            run_max_processes: 1,
            run_open_files: 64,
            run_extra_time_sec: 0.2,
            run_fsize_kb: 65_536,
        };

        let queue = RedisQueue::new(&redis_url, queue_key).unwrap();
        let metrics = WorkerMetrics::new(1, 3);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let handle = tokio::spawn(run_worker_pool(
            cfg,
            pool.clone(),
            queue.clone(),
            metrics.clone(),
            shutdown_rx,
        ));

        // Wrzucamy 5 różnorodnych zgłoszeń naraz (C++20, Python3, testlib.h OK/WA, CUnit ASan OK/RE)
        let payloads: Vec<(i32, &str, &str)> = vec![
            (
                1,
                "cpp20",
                "#include <iostream>\nint main(){ long long a,b; std::cin>>a>>b; std::cout<<a+b<<'\\n'; }",
            ),
            (
                1,
                "python3",
                "import sys\na, b = map(int, sys.stdin.read().split())\nprint(a + b)\n",
            ),
            (
                3,
                "cpp20",
                "#include <iostream>\nint main(){ long long n; std::cin>>n; std::cout<<1<<' '<<(n-1)<<'\\n'; }",
            ),
            (
                4,
                "c17",
                r#"#include <stddef.h>
#include <stdlib.h>
int *copy_positive(const int *src, size_t n, size_t *out_len) {
    size_t c = 0;
    for (size_t i = 0; i < n; ++i) if (src[i] > 0) ++c;
    *out_len = c;
    if (!c) return NULL;
    int *r = malloc(c * sizeof(int));
    size_t p = 0;
    for (size_t i = 0; i < n; ++i) if (src[i] > 0) r[p++] = src[i];
    return r;
}"#,
            ),
            (
                4,
                "c17",
                r#"#include <stddef.h>
#include <stdlib.h>
int *copy_positive(const int *src, size_t n, size_t *out_len) {
    *out_len = 1;
    int *r = malloc(sizeof(int));
    r[1] = src ? src[0] : 0; /* celowy heap-buffer-overflow wykrywany przez ASan */
    return r;
}"#,
            ),
        ];

        let mut ids = Vec::new();
        for (pid, lang, code) in payloads {
            let sid: i64 = sqlx::query_scalar(
                "INSERT INTO submissions (problem_id, source_code, status, language) VALUES ($1, $2, 'PENDING', $3) RETURNING id",
            )
            .bind(pid)
            .bind(code)
            .bind(lang)
            .fetch_one(&pool)
            .await
            .unwrap();
            ids.push(sid);
        }
        let _ = queue.enqueue_many(&ids).await;

        let mut peak_workers = 1usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            peak_workers = peak_workers.max(metrics.active_workers());
            let remaining: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM submissions WHERE id = ANY($1) AND status IN ('PENDING', 'RUNNING')",
            )
            .bind(&ids)
            .fetch_one(&pool)
            .await
            .unwrap();
            if remaining == 0 {
                break;
            }
            assert!(Instant::now() < deadline, "Timeout oczekiwania na ocenę zgłoszeń przez pulę");
            tokio::time::sleep(Duration::from_millis(80)).await;
        }

        // Autoskaler musiał powołać dodatkowe workery (powyżej `min_workers = 1`)
        assert!(
            peak_workers >= 2,
            "Oczekiwano skalowania w górę powyżej 1 workera, zaobserwowano max {peak_workers}"
        );

        let statuses: Vec<String> = sqlx::query_scalar(
            "SELECT status FROM submissions WHERE id = ANY($1) ORDER BY id ASC",
        )
        .bind(&ids)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(statuses, vec!["OK", "OK", "OK", "OK", "RE"]);

        // Czekamy na automatyczne wygaszenie dynamicznych workerów z powrotem do `min_workers = 1`
        let scale_down_deadline = Instant::now() + Duration::from_secs(8);
        while metrics.active_workers() > 1 && Instant::now() < scale_down_deadline {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        assert_eq!(
            metrics.active_workers(),
            1,
            "Nadmiarowe workery powinny wygasić się do min_workers=1 po okresie bezczynności"
        );

        let _ = shutdown_tx.send(true);
        handle.await.unwrap();

        pool.close().await;
        let mut cleanup = sqlx::PgConnection::connect(&db_url).await.unwrap();
        sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema_name} CASCADE"))
            .execute(&mut cleanup)
            .await
            .unwrap();
    }
}
