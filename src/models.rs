use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Wszystkie dozwolone stany zgłoszenia oraz pojedynczego testu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmissionStatus {
    Pending,
    Running,
    Ok,
    WrongAnswer,
    TimeLimitExceeded,
    MemoryLimitExceeded,
    RuntimeError,
    CompilationError,
    SystemError,
}

impl SubmissionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Running => "RUNNING",
            Self::Ok => "OK",
            Self::WrongAnswer => "WA",
            Self::TimeLimitExceeded => "TLE",
            Self::MemoryLimitExceeded => "MLE",
            Self::RuntimeError => "RE",
            Self::CompilationError => "CE",
            Self::SystemError => "SE",
        }
    }
}

/// Limity zasobów przypisane do zadania w tabeli `problems`.
#[derive(Debug, Clone, Copy)]
pub struct ProblemLimits {
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
}

/// Definicja pojedynczego przypadku testowego z tabeli `test_cases`.
#[derive(Debug, Clone)]
pub struct TestCaseSpec {
    pub id: i64,
    pub ordinal: i32,
    pub name: String,
    pub input_path: String,
    pub expected_output_path: String,
}

/// Wynik etapu kompilacji C++20 w `isolate`.
#[derive(Debug)]
pub enum CompilationOutcome {
    Success {
        binary: Vec<u8>,
        compiler_output: Option<String>,
    },
    CompilationError {
        compiler_output: String,
    },
}

/// Wynik pojedynczego przypadku testowego wykonanego w `isolate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestRunOutcome {
    pub status: SubmissionStatus,
    pub execution_time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
}

/// Wylicza końcowy werdykt zgłoszenia na podstawie listy wyników testów (styl SIO2 / OI):
/// - `OK` wtedy i tylko wtedy, gdy wszystkie testy zakończyły się `OK`,
/// - w przeciwnym razie zwraca status pierwszego testu (wg `ordinal`), który nie uzyskał `OK`,
/// - czas oraz pamięć zgłoszenia to maksimum (`MAX`) ze wszystkich uruchomionych testów.
pub fn aggregate_test_outcomes(outcomes: &[TestRunOutcome]) -> TestRunOutcome {
    let overall_status = outcomes
        .iter()
        .map(|o| o.status)
        .find(|&st| st != SubmissionStatus::Ok)
        .unwrap_or(SubmissionStatus::Ok);

    let max_time_ms = outcomes.iter().filter_map(|o| o.execution_time_ms).max();
    let max_memory_kb = outcomes.iter().filter_map(|o| o.memory_kb).max();

    TestRunOutcome {
        status: overall_status,
        execution_time_ms: max_time_ms,
        memory_kb: max_memory_kb,
    }
}

/// Payload przyjmowany przez `POST /submissions`.
#[derive(Debug, Deserialize)]
pub struct CreateSubmissionRequest {
    pub problem_id: i32,
    pub source_code: String,
}

/// Odpowiedź zwracana bezpośrednio po przyjęciu zgłoszenia (`201 Created`).
#[derive(Debug, Serialize)]
pub struct CreateSubmissionResponse {
    pub id: i64,
    pub status: String,
}

/// Pojedynczy wiersz raportu testowego zwracany w `GET /submissions/:id`.
#[derive(Debug, Serialize)]
pub struct TestResultDto {
    pub test_case_id: i64,
    pub ordinal: i32,
    pub test_name: String,
    pub status: String,
    pub execution_time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
}

/// Pełny widok zgłoszenia wraz z werdyktami cząstkowymi dla każdego testu osobno.
#[derive(Debug, Serialize)]
pub struct SubmissionDto {
    pub id: i64,
    pub problem_id: i32,
    pub source_code: String,
    pub status: String,
    pub execution_time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub compiler_output: Option<String>,
    pub created_at: DateTime<Utc>,
    pub test_results: Vec<TestResultDto>,
}

/// Skrócona informacja o zadaniu zwracana przez `GET /problems`.
#[derive(Debug, Serialize)]
pub struct ProblemSummaryDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub test_count: i64,
}

/// Publiczna metadana przypadku testowego (bez ujawniania ścieżek i treści ukrytych testów).
#[derive(Debug, Serialize)]
pub struct ProblemTestCaseInfoDto {
    pub id: i64,
    pub ordinal: i32,
    pub name: String,
    pub is_sample: bool,
}

/// Szczegóły zadania zwracane przez `GET /problems/:id`.
#[derive(Debug, Serialize)]
pub struct ProblemDetailDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub statement: String,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub test_cases: Vec<ProblemTestCaseInfoDto>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_sio2_verdicts_properly() {
        let all_ok = vec![
            TestRunOutcome {
                status: SubmissionStatus::Ok,
                execution_time_ms: Some(2),
                memory_kb: Some(460),
            },
            TestRunOutcome {
                status: SubmissionStatus::Ok,
                execution_time_ms: Some(15),
                memory_kb: Some(1024),
            },
        ];
        let summary = aggregate_test_outcomes(&all_ok);
        assert_eq!(summary.status, SubmissionStatus::Ok);
        assert_eq!(summary.execution_time_ms, Some(15));
        assert_eq!(summary.memory_kb, Some(1024));

        let mixed = vec![
            TestRunOutcome {
                status: SubmissionStatus::Ok,
                execution_time_ms: Some(2),
                memory_kb: Some(468),
            },
            TestRunOutcome {
                status: SubmissionStatus::WrongAnswer,
                execution_time_ms: Some(3),
                memory_kb: Some(472),
            },
            TestRunOutcome {
                status: SubmissionStatus::TimeLimitExceeded,
                execution_time_ms: Some(1100),
                memory_kb: Some(512),
            },
        ];
        let summary_mixed = aggregate_test_outcomes(&mixed);
        assert_eq!(summary_mixed.status, SubmissionStatus::WrongAnswer);
        assert_eq!(summary_mixed.execution_time_ms, Some(1100));
        assert_eq!(summary_mixed.memory_kb, Some(512));
    }
}
