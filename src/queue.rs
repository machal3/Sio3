use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use redis::aio::MultiplexedConnection;
use redis::AsyncConnectionConfig;
use tokio::sync::{Mutex, Notify};
use tokio::time::timeout;

/// Cienka warstwa kolejki FIFO w Redisie oparta o parę `LPUSH` + `BRPOP`,
/// ze współdzielonym połączeniem multipleksowanym dla API oraz natychmiastowym
/// powiadamianiem puli workerów (`Notify`) o nowych zadaniach.
#[derive(Clone)]
pub struct RedisQueue {
    client: redis::Client,
    queue_key: String,
    shared_conn: Arc<Mutex<Option<MultiplexedConnection>>>,
    work_notify: Arc<Notify>,
}

impl RedisQueue {
    pub fn new(redis_url: &str, queue_key: String) -> Result<Self> {
        let client = redis::Client::open(redis_url)
            .context("Niepoprawny format adresu REDIS_URL")?;
        Ok(Self {
            client,
            queue_key,
            shared_conn: Arc::new(Mutex::new(None)),
            work_notify: Arc::new(Notify::new()),
        })
    }

    pub fn queue_key(&self) -> &str {
        &self.queue_key
    }

    /// Budzi autoskaler i oczekujące workery natychmiast po pojawieniu się nowych zgłoszeń.
    pub fn notify_work_available(&self) {
        self.work_notify.notify_waiters();
    }

    /// Zwraca uchwyt powiadomień o nowej pracy w kolejce.
    pub fn work_notifier(&self) -> Arc<Notify> {
        self.work_notify.clone()
    }

    async fn get_shared_conn(&self) -> Result<MultiplexedConnection> {
        let mut guard = self.shared_conn.lock().await;
        if let Some(conn) = guard.as_ref() {
            return Ok(conn.clone());
        }
        let cfg = AsyncConnectionConfig::new()
            .set_connection_timeout(Duration::from_millis(1200))
            .set_response_timeout(Duration::from_millis(1200));
        let conn = self
            .client
            .get_multiplexed_async_connection_with_config(&cfg)
            .await
            .context("Brak połączenia z Redisem")?;
        *guard = Some(conn.clone());
        Ok(conn)
    }

    async fn invalidate_shared_conn(&self) {
        let mut guard = self.shared_conn.lock().await;
        *guard = None;
    }

    /// Szybki test żywotności połączenia z Redisem wykorzystywany przez endpoint `/health`.
    pub async fn ping(&self) -> Result<()> {
        let fut = async {
            let mut conn = self.get_shared_conn().await?;
            let pong: Result<String, _> = redis::cmd("PING").query_async(&mut conn).await;
            match pong {
                Ok(resp) if resp == "PONG" => Ok(()),
                Ok(resp) => bail!("Nieoczekiwana odpowiedź PING z Redisa: {resp}"),
                Err(err) => {
                    self.invalidate_shared_conn().await;
                    Err(err).context("Komenda PING nie powiodła się")
                }
            }
        };

        timeout(Duration::from_millis(1500), fut)
            .await
            .context("Przekroczono limit czasu odpowiedzi Redisa (1.5 s)")?
    }

    /// Zwraca bieżącą długość kolejki w Redisie (`LLEN`) dla autoskalera puli workerów.
    pub async fn queue_len(&self) -> Result<usize> {
        let fut = async {
            let mut conn = self.get_shared_conn().await?;
            let res: Result<usize, _> = redis::cmd("LLEN")
                .arg(&self.queue_key)
                .query_async(&mut conn)
                .await;
            match res {
                Ok(len) => Ok(len),
                Err(err) => {
                    self.invalidate_shared_conn().await;
                    Err(err).context("Błąd wykonania `LLEN` w Redisie")
                }
            }
        };

        timeout(Duration::from_millis(1000), fut)
            .await
            .context("Przekroczono czas oczekiwania na `LLEN` w Redisie")?
    }

    /// Otwiera dedykowane połączenie asynchroniczne dla pojedynczego workera (`BRPOP` blokuje strumień).
    pub async fn connect_worker(&self) -> Result<MultiplexedConnection> {
        let cfg = AsyncConnectionConfig::new()
            .set_connection_timeout(Duration::from_secs(3))
            .set_response_timeout(Duration::from_secs(15));
        self.client
            .get_multiplexed_async_connection_with_config(&cfg)
            .await
            .context("Nie udało się połączyć workera z serwerem Redis")
    }

    /// Wrzuca identyfikator zgłoszenia na kolejkę (`LPUSH`) i powiadamia pulę workerów.
    pub async fn enqueue(&self, submission_id: i64) -> Result<()> {
        self.enqueue_many(&[submission_id]).await
    }

    pub async fn enqueue_many(&self, submission_ids: &[i64]) -> Result<()> {
        if submission_ids.is_empty() {
            return Ok(());
        }
        let fut = async {
            let mut conn = self.get_shared_conn().await?;
            let res: Result<usize, _> = redis::cmd("LPUSH")
                .arg(&self.queue_key)
                .arg(submission_ids)
                .query_async(&mut conn)
                .await;
            if res.is_err() {
                self.invalidate_shared_conn().await;
                let mut retry_conn = self.get_shared_conn().await?;
                let _: usize = redis::cmd("LPUSH")
                    .arg(&self.queue_key)
                    .arg(submission_ids)
                    .query_async(&mut retry_conn)
                    .await
                    .context("Błąd wykonania komendy `LPUSH` w Redisie")?;
            }
            Ok(())
        };

        let result = timeout(Duration::from_millis(1500), fut)
            .await
            .context("Przekroczono czas oczekiwania na `LPUSH` w Redisie")
            .and_then(|r| r);

        // Powiadamiamy autoskaler niezależnie od wyniku Redisa (obsługa fallbacku PostgreSQL).
        self.notify_work_available();
        result
    }

    /// Czeka maksymalnie `timeout_secs` sekund na zgłoszenie z końca kolejki (`BRPOP`).
    pub async fn dequeue_blocking(
        &self,
        conn: &mut MultiplexedConnection,
        timeout_secs: u64,
    ) -> Result<Option<i64>> {
        let popped: Option<(String, i64)> = redis::cmd("BRPOP")
            .arg(&self.queue_key)
            .arg(timeout_secs)
            .query_async(conn)
            .await
            .context("Błąd wykonania komendy `BRPOP` w Redisie")?;

        Ok(popped.map(|(_key, submission_id)| submission_id))
    }
}
