use std::time::Duration;

use anyhow::{bail, Context, Result};
use redis::aio::MultiplexedConnection;
use redis::AsyncConnectionConfig;
use tokio::time::timeout;

/// Cienka warstwa kolejki FIFO w Redisie oparta o parę `LPUSH` + `BRPOP`.
#[derive(Clone)]
pub struct RedisQueue {
    client: redis::Client,
    queue_key: String,
}

impl RedisQueue {
    pub fn new(redis_url: &str, queue_key: String) -> Result<Self> {
        let client = redis::Client::open(redis_url)
            .context("Niepoprawny format adresu REDIS_URL")?;
        Ok(Self { client, queue_key })
    }

    pub fn queue_key(&self) -> &str {
        &self.queue_key
    }

    /// Szybki test żywotności połączenia z Redisem wykorzystywany przez endpoint `/health`.
    pub async fn ping(&self) -> Result<()> {
        let fut = async {
            let mut conn = self
                .client
                .get_multiplexed_async_connection()
                .await
                .context("Brak połączenia z Redisem")?;
            let pong: String = redis::cmd("PING")
                .query_async(&mut conn)
                .await
                .context("Komenda PING nie powiodła się")?;
            if pong != "PONG" {
                bail!("Nieoczekiwana odpowiedź PING z Redisa: {pong}");
            }
            Ok(())
        };

        timeout(Duration::from_millis(1500), fut)
            .await
            .context("Przekroczono limit czasu odpowiedzi Redisa (1.5 s)")?
    }

    /// Otwiera dedykowane połączenie asynchroniczne dla workera z dłuższym timeoutem odpowiedzi.
    pub async fn connect_worker(&self) -> Result<MultiplexedConnection> {
        let cfg = AsyncConnectionConfig::new().set_response_timeout(Duration::from_secs(15));
        self.client
            .get_multiplexed_async_connection_with_config(&cfg)
            .await
            .context("Nie udało się połączyć workera z serwerem Redis")
    }

    /// Wrzuca identyfikator zgłoszenia na kolejkę (`LPUSH`).
    pub async fn enqueue(&self, submission_id: i64) -> Result<()> {
        self.enqueue_many(&[submission_id]).await
    }

    pub async fn enqueue_many(&self, submission_ids: &[i64]) -> Result<()> {
        if submission_ids.is_empty() {
            return Ok(());
        }
        let fut = async {
            let mut conn = self
                .client
                .get_multiplexed_async_connection()
                .await
                .context("Nie udało się uzyskać połączenia z Redisem w API")?;

            let _: usize = redis::cmd("LPUSH")
                .arg(&self.queue_key)
                .arg(submission_ids)
                .query_async(&mut conn)
                .await
                .context("Błąd wykonania komendy `LPUSH` w Redisie")?;

            Ok(())
        };

        timeout(Duration::from_millis(1500), fut)
            .await
            .context("Przekroczono czas oczekiwania na `LPUSH` w Redisie")?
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
