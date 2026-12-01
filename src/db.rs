use anyhow::{Context, Result};
use sqlx::migrate::{Migrate, Migrator};
use sqlx::{Acquire, PgConnection, PgPool};
use tracing::info;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");
static LEGACY_MIGRATOR: Migrator = sqlx::migrate!("./legacy_migrations");
const BASELINE_VERSION: i64 = 18;

/// Wykonuje bezpieczną aktualizację schematu bazy danych i uruchamia migracje `sqlx`.
pub async fn init_and_migrate(pool: &PgPool) -> Result<()> {
    let mut conn = pool
        .acquire()
        .await
        .context("Nie udało się pobrać połączenia z puli do wykonania migracji")?;
    // Blokada SQLx jest sesyjna. Po przerwaniu migracji zamknięcie połączenia ją zwolni.
    conn.close_on_drop();
    migrate_connection(&mut conn).await
}

async fn migrate_connection(conn: &mut PgConnection) -> Result<()> {
    // SQLx używa tej samej blokady i może ją ponownie uzyskać w tej samej sesji.
    conn.lock()
        .await
        .context("Nie udało się zablokować migracji")?;
    let result = migrate_locked(conn).await;
    let unlock = conn.unlock().await;
    result?;
    unlock.context("Nie udało się zwolnić blokady migracji")?;
    Ok(())
}

async fn migrate_locked(conn: &mut PgConnection) -> Result<()> {
    conn.ensure_migrations_table().await?;
    let has_legacy_history: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version < $1)")
            .bind(BASELINE_VERSION)
            .fetch_one(&mut *conn)
            .await?;

    if has_legacy_history {
        upgrade_legacy_v01(conn).await?;
        LEGACY_MIGRATOR
            .run(&mut *conn)
            .await
            .context("Nie udało się dokończyć wcześniejszych migracji SQL")?;

        let baseline = MIGRATOR
            .iter()
            .find(|migration| migration.version == BASELINE_VERSION)
            .context("Brak migracji inicjalizującej w katalogu migrations/")?;

        // Po migracji 017 baza ma już schemat z 018. Wymieniamy wyłącznie wpisy SQLx.
        let mut tx = conn.begin().await?;
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version < $1")
            .bind(BASELINE_VERSION)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            r#"
            INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
            VALUES ($1, $2, TRUE, $3, 0)
            "#,
        )
        .bind(baseline.version)
        .bind(baseline.description.as_ref())
        .bind(baseline.checksum.as_ref())
        .execute(&mut *tx)
        .await?;
        tx.commit()
            .await
            .context("Nie udało się zapisać migracji inicjalizującej dla istniejącej bazy")?;
    }

    MIGRATOR
        .run(&mut *conn)
        .await
        .context("Nie udało się wykonać migracji SQL")?;
    Ok(())
}

/// Dostosowuje tabelę zgłoszeń i sumę kontrolną pierwszej migracji z wersji v0.1.
async fn upgrade_legacy_v01(conn: &mut PgConnection) -> Result<()> {
    let has_legacy_v01: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM information_schema.columns
            WHERE table_schema = current_schema()
              AND table_name = 'submissions'
              AND column_name = 'time_ms'
        )
        "#,
    )
    .fetch_one(&mut *conn)
    .await
    .context("Błąd sprawdzania wersji schematu tabeli `submissions`")?;

    if has_legacy_v01 {
        info!("Wykryto schemat starszej wersji v0.1 — wykonuję bezstratną aktualizację in-place...");

        let m1_checksum = LEGACY_MIGRATOR
            .iter()
            .find(|migration| migration.version == 1)
            .context("Brak migracji 001 w archiwum migracji")?
            .checksum
            .as_ref();

        let mut tx = conn
            .begin()
            .await
            .context("Nie udało się rozpocząć transakcji aktualizacji v0.1")?;

        sqlx::query("ALTER TABLE submissions ALTER COLUMN id TYPE BIGINT")
            .execute(&mut *tx)
            .await?;

        sqlx::query("ALTER TABLE submissions RENAME COLUMN time_ms TO execution_time_ms")
            .execute(&mut *tx)
            .await?;

        sqlx::query("ALTER TABLE submissions ALTER COLUMN status DROP DEFAULT")
            .execute(&mut *tx)
            .await?;

        sqlx::query("ALTER TABLE submissions ALTER COLUMN status TYPE TEXT")
            .execute(&mut *tx)
            .await?;

        sqlx::query("UPDATE submissions SET status = 'PENDING' WHERE status = 'QUEUED'")
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            r#"
            UPDATE submissions
            SET status = 'SE'
            WHERE status NOT IN ('PENDING', 'RUNNING', 'OK', 'WA', 'TLE', 'MLE', 'RE', 'CE', 'SE')
            "#,
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query("ALTER TABLE submissions ALTER COLUMN status SET DEFAULT 'PENDING'")
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            r#"
            DO $$
            BEGIN
                IF NOT EXISTS (
                    SELECT 1
                    FROM pg_constraint c
                    JOIN pg_namespace n ON n.oid = c.connamespace
                    WHERE n.nspname = current_schema()
                      AND c.conname = 'submissions_status_check'
                ) THEN
                    ALTER TABLE submissions
                        ADD CONSTRAINT submissions_status_check
                        CHECK (status IN ('PENDING', 'RUNNING', 'OK', 'WA', 'TLE', 'MLE', 'RE', 'CE', 'SE'));
                END IF;
            END $$
            "#,
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            CREATE INDEX IF NOT EXISTS idx_submissions_status_created_at
                ON submissions (status, created_at DESC)
            "#,
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            UPDATE _sqlx_migrations
            SET checksum = $1, description = 'init'
            WHERE version = 1
            "#,
        )
        .bind(m1_checksum)
        .execute(&mut *tx)
        .await?;

        tx.commit()
            .await
            .context("Nie udało się zatwierdzić aktualizacji ze schematu v0.1")?;

        info!("Schemat v0.1 zaktualizowany pomyślnie — wszystkie wcześniejsze zgłoszenia zachowane");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;

    #[tokio::test]
    async fn upgrades_legacy_v01_schema_preserving_submissions() {
        dotenvy::dotenv().ok();
        let db_url =
            std::env::var("DATABASE_URL").expect("DATABASE_URL wymagane do testu migracji");

        let mut conn = PgConnection::connect(&db_url).await.unwrap();
        let schema_name = format!("pw_judge_test_v01_upgrade_{}", std::process::id());

        sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema_name} CASCADE"))
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::query(&format!("CREATE SCHEMA {schema_name}"))
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::query(&format!("SET search_path TO {schema_name}"))
            .execute(&mut conn)
            .await
            .unwrap();

        // Odtwarzamy dokładny stan starej bazy v0.1 (inna suma kontrolna w _sqlx_migrations, kolumna `time_ms`, status `QUEUED`)
        sqlx::query(
            r#"
            CREATE TABLE _sqlx_migrations (
                version BIGINT PRIMARY KEY,
                description TEXT NOT NULL,
                installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
                success BOOLEAN NOT NULL,
                checksum BYTEA NOT NULL,
                execution_time BIGINT NOT NULL
            )
            "#,
        )
        .execute(&mut conn)
        .await
        .unwrap();

        sqlx::query(
            r#"
            INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
            VALUES (1, 'init', TRUE, decode('deadbeef', 'hex'), 1000)
            "#,
        )
        .execute(&mut conn)
        .await
        .unwrap();

        sqlx::query(
            r#"
            CREATE TABLE submissions (
                id SERIAL PRIMARY KEY,
                problem_id INTEGER NOT NULL,
                source_code TEXT NOT NULL,
                status VARCHAR(32) NOT NULL DEFAULT 'QUEUED',
                time_ms INTEGER,
                memory_kb INTEGER,
                compiler_output TEXT,
                created_at TIMESTAMPTZ NOT NULL DEFAULT now()
            )
            "#,
        )
        .execute(&mut conn)
        .await
        .unwrap();

        sqlx::query(
            r#"
            INSERT INTO submissions (problem_id, source_code, status, time_ms, memory_kb)
            VALUES
                (1, 'int main() { return 0; }', 'OK', 2, 720),
                (1, 'int main() {}', 'QUEUED', NULL, NULL)
            "#,
        )
        .execute(&mut conn)
        .await
        .unwrap();

        // Aktualizacja kończy się przejściem na wspólną migrację inicjalizującą.
        migrate_connection(&mut conn).await.unwrap();
        migrate_connection(&mut conn).await.unwrap();

        let versions: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&mut conn)
                .await
                .unwrap();
        assert_eq!(versions, MIGRATOR.iter().map(|m| m.version).collect::<Vec<_>>());

        let rows: Vec<(i64, String, Option<i32>, Option<i32>)> = sqlx::query_as(
            "SELECT id, status, execution_time_ms, memory_kb FROM submissions ORDER BY id ASC",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (1, "OK".to_string(), Some(2), Some(720)));
        assert_eq!(rows[1], (2, "PENDING".to_string(), None, None));

        let test_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM test_cases WHERE problem_id = 1")
                .fetch_one(&mut conn)
                .await
                .unwrap();
        assert_eq!(test_count, 4);

        sqlx::query(&format!("DROP SCHEMA {schema_name} CASCADE"))
            .execute(&mut conn)
            .await
            .unwrap();
    }
}
