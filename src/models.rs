use anyhow::{bail, Result};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Domyślny zestaw języków dla zadań typu I/O (`cpp_io`).
pub const DEFAULT_IO_LANGUAGES: [&str; 4] = ["cpp20", "cpp17", "c17", "python3"];

/// Obsługiwane języki programowania zgłoszeń.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Cpp20,
    Cpp17,
    C17,
    Python3,
}

impl Language {
    pub fn from_db_str(raw: &str) -> Result<Self> {
        match raw {
            "cpp20" => Ok(Self::Cpp20),
            "cpp17" => Ok(Self::Cpp17),
            "c17" => Ok(Self::C17),
            "python3" => Ok(Self::Python3),
            other => bail!("Nieobsługiwany język programowania: {other}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cpp20 => "cpp20",
            Self::Cpp17 => "cpp17",
            Self::C17 => "c17",
            Self::Python3 => "python3",
        }
    }
}

pub fn default_io_languages_vec() -> Vec<String> {
    DEFAULT_IO_LANGUAGES
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub fn normalize_allowed_languages(raw: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for item in raw {
        let lang = Language::from_db_str(item.trim())?;
        let key = lang.as_str().to_string();
        if !out.contains(&key) {
            out.push(key);
        }
    }
    if out.is_empty() {
        bail!("Wybierz co najmniej jeden dozwolony język");
    }
    Ok(out)
}

pub fn resolve_effective_languages(
    eval_mode: &str,
    problem_languages: Option<&[String]>,
    group_languages: Option<&[String]>,
) -> Vec<String> {
    if eval_mode == "c_unit" {
        return vec![Language::C17.as_str().to_string()];
    }
    if let Some(langs) = problem_languages {
        if !langs.is_empty() {
            return langs.to_vec();
        }
    }
    if let Some(langs) = group_languages {
        if !langs.is_empty() {
            return langs.to_vec();
        }
    }
    default_io_languages_vec()
}

/// Tryb ewaluacji zadania skonfigurowany w tabeli `problems`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalMode {
    /// Klasyczny program C++20 (`stdin` -> `stdout`), oceniany porównaniem tekstu lub sprawdzaczką `testlib.h`.
    CppIo,
    /// Moduł w języku C17 kompilowany z `-fsanitize=address,undefined` i linkowany z testami jednostkowymi (`harness.c`).
    CUnit,
}

impl EvalMode {
    pub fn from_db_str(raw: &str) -> Result<Self> {
        match raw {
            "cpp_io" => Ok(Self::CppIo),
            "c_unit" => Ok(Self::CUnit),
            other => bail!("Nieznany tryb ewaluacji zadania w bazie: {other}"),
        }
    }
}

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
    pub is_sample: bool,
    pub id: i64,
    pub ordinal: i32,
    pub name: String,
    pub input_path: String,
    pub expected_output_path: String,
    /// Punkty całej grupy, do której należy test (test nie ma własnych punktów).
    pub points: i32,
    pub group_number: i32,
}

/// Wynik etapu kompilacji C++20 lub C17+ASan/UBSan w `isolate`.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRunOutcome {
    pub status: SubmissionStatus,
    pub execution_time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub diagnostic: Option<String>,
}

/// Wylicza końcowy werdykt zgłoszenia na podstawie listy wyników testów (styl SIO2 / OI).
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
        diagnostic: None,
    }
}

/// Payload przyjmowany przez `POST /api/submit` oraz `POST /api/submissions`.
#[derive(Debug, Deserialize)]
pub struct CreateSubmissionRequest {
    pub problem_id: i32,
    pub source_code: String,
    pub group_id: Option<i32>,
    #[serde(default)]
    pub language: Option<String>,
}

/// Odpowiedź zwracana bezpośrednio po przyjęciu zgłoszenia (`201 Created`).
#[derive(Debug, Serialize)]
pub struct CreateSubmissionResponse {
    pub id: i64,
    pub status: String,
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<i32>,
}

/// Parametry zapytania `GET /api/submissions?problem_id=...&group_id=...&limit=...`.
#[derive(Debug, Deserialize)]
pub struct ListSubmissionsQuery {
    pub problem_id: Option<i32>,
    pub group_id: Option<i32>,
    pub limit: Option<i64>,
}

/// Skrócony wiersz historii ostatnich zgłoszeń (bez `source_code`).
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SubmissionSummaryDto {
    pub id: i64,
    pub problem_id: i32,
    pub problem_title: String,
    pub group_id: Option<i32>,
    pub group_slug: Option<String>,
    pub group_name: Option<String>,
    pub language: String,
    pub status: String,
    pub execution_time_ms: Option<i32>,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub score: Option<i32>,
    pub max_score: Option<i32>,
    pub created_at: DateTime<Utc>,
}

/// Pojedynczy wiersz raportu testowego zwracany w `GET /submissions/:id`.
#[derive(Debug, Clone, Serialize)]
pub struct TestResultDto {
    pub test_case_id: i64,
    pub ordinal: i32,
    pub test_order: i32,
    pub test_name: String,
    pub status: String,
    pub execution_time_ms: Option<i32>,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub points: i32,
    pub max_points: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    /// Numer grupy testów (podzadania); wynik grupy = minimum `points` jej testów.
    pub group_number: Option<i32>,
}

/// Publiczny widok zgłoszenia zwracany przez `GET /api/submissions/:id`.
#[derive(Debug, Serialize)]
pub struct SubmissionDto {
    pub id: i64,
    pub problem_id: i32,
    pub problem_title: String,
    pub problem_slug: String,
    pub problem_eval_mode: String,
    pub problem_time_limit_ms: i32,
    pub problem_memory_limit_kb: i32,
    pub group_id: Option<i32>,
    pub group_slug: Option<String>,
    pub group_name: Option<String>,
    pub language: String,
    pub source_code: String,
    pub status: String,
    pub execution_time_ms: Option<i32>,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub score: Option<i32>,
    pub max_score: Option<i32>,
    pub compiler_output: Option<String>,
    pub created_at: DateTime<Utc>,
    pub test_results: Vec<TestResultDto>,
    pub submission_results: Vec<TestResultDto>,
}

/// Skrócona informacja o zadaniu zwracana przez `GET /problems`.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ProblemSummaryDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub eval_mode: String,
    pub has_custom_checker: bool,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub test_count: i64,
    pub max_points: i32,
}

/// Wiersz bazy zadań ćwiczeniowca / administratora (`GET /api/admin/problems`).
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct BankProblemDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub eval_mode: String,
    pub has_custom_checker: bool,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub test_count: i64,
    pub max_points: i32,
    pub owner_id: Option<i32>,
    pub owner_username: Option<String>,
    pub is_shared: bool,
    pub can_edit: bool,
    pub group_count: i64,
    pub created_at: DateTime<Utc>,
}

/// Publiczna metadana przypadku testowego.
#[derive(Debug, Serialize)]
pub struct ProblemTestCaseInfoDto {
    pub id: i64,
    pub ordinal: i32,
    pub test_order: i32,
    pub name: String,
    pub group_number: i32,
    pub is_sample: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_output: Option<String>,
}

/// Szczegóły zadania zwracane przez `GET /problems/:id`.
#[derive(Debug, Serialize)]
pub struct ProblemDetailDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub statement: String,
    pub statement_md: String,
    pub eval_mode: String,
    pub has_custom_checker: bool,
    pub starter_code: String,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub max_points: i32,
    pub max_submissions_per_user: Option<i32>,
    pub allowed_languages: Option<Vec<String>>,
    /// Liczba zgłoszeń zalogowanego użytkownika do tego zadania (0 dla anonimowego).
    pub my_submissions: i64,
    pub owner_id: Option<i32>,
    pub is_shared: bool,
    pub groups: Vec<TestGroupDto>,
    pub test_cases: Vec<ProblemTestCaseInfoDto>,
}

/// Grupa testów (podzadanie) zadania.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct TestGroupDto {
    pub id: i64,
    pub number: i32,
    pub name: String,
    pub points: i32,
    pub test_count: i64,
}

/// Karta grupy zwracana przez `GET /api/groups`.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GroupSummaryDto {
    pub id: i32,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub is_public: bool,
    pub allowed_languages: Vec<String>,
    pub problem_count: i64,
    pub created_at: DateTime<Utc>,
    pub owner_id: Option<i32>,
}

/// Zadanie przypisane do grupy zwracane w `GET /api/groups/:slug`.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GroupProblemDto {
    pub id: i32,
    pub slug: String,
    pub title: String,
    pub eval_mode: String,
    pub has_custom_checker: bool,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub test_count: i64,
    pub max_points: i32,
    pub display_order: i32,
    pub category_id: i32,
    pub due_date: Option<NaiveDate>,
    pub max_submissions_per_user: Option<i32>,
    pub allowed_languages: Option<Vec<String>>,
    pub is_shared: bool,
    pub can_edit: bool,
    pub user_submission_count: i64,
    pub user_solved: bool,
    pub user_last_status: Option<String>,
    pub user_best_score: Option<i32>,
    pub user_best_submission_id: Option<i64>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct GroupTaskCategoryDto {
    pub id: i32,
    pub name: String,
    pub display_order: i32,
}

#[derive(Debug, Deserialize)]
pub struct CreateGroupTaskCategoryRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroupTaskCategoryRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct ReorderGroupTaskCategoriesRequest {
    pub ordered_category_ids: Vec<i32>,
}

#[derive(Debug, Deserialize)]
pub struct DeleteGroupTaskCategoryQuery {
    #[serde(default)]
    pub remove_tasks: bool,
    pub target_category_id: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct DeleteGroupTaskCategoryResponse {
    pub categories: Vec<GroupTaskCategoryDto>,
    pub moved_to_category_id: Option<i32>,
    pub affected_tasks: u64,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroupTaskRequest {
    pub category_id: i32,
    pub due_date: Option<NaiveDate>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BulkGroupTasksRequest {
    MoveCategory {
        problem_ids: Vec<i32>,
        category_id: i32,
    },
    SetDueDate {
        problem_ids: Vec<i32>,
        due_date: Option<NaiveDate>,
    },
    Detach {
        problem_ids: Vec<i32>,
    },
    DeletePermanent {
        problem_ids: Vec<i32>,
    },
    Reorder {
        ordered_problem_ids: Vec<i32>,
    },
}

/// Szczegóły grupy wraz z uporządkowaną listą zadań (`GET /api/groups/:slug`).
#[derive(Debug, Serialize)]
pub struct GroupDetailDto {
    pub id: i32,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub is_public: bool,
    pub allowed_languages: Vec<String>,
    pub created_at: DateTime<Utc>,
    /// Czy oglądający może zarządzać grupą (admin albo ćwiczeniowiec-właściciel).
    pub can_manage: bool,
    pub problems: Vec<GroupProblemDto>,
    pub categories: Vec<GroupTaskCategoryDto>,
}

/// Payload `POST /api/admin/groups`.
#[derive(Debug, Deserialize)]
pub struct CreateGroupRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub is_public: bool,
    #[serde(default)]
    pub allowed_languages: Option<Vec<String>>,
}

/// Payload `PATCH /api/admin/groups/:group_id`.
#[derive(Debug, Deserialize)]
pub struct UpdateGroupRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub is_public: bool,
    #[serde(default)]
    pub allowed_languages: Option<Vec<String>>,
}

fn default_true() -> bool {
    true
}

/// Payload `POST /api/admin/groups/:group_id/attach-problem`.
#[derive(Debug, Deserialize)]
pub struct AttachProblemRequest {
    pub problem_id: i32,
    pub category_id: Option<i32>,
    pub due_date: Option<NaiveDate>,
    pub display_order: Option<i32>,
}

/// Payload `PATCH /api/admin/problems/:problem_id`.
#[derive(Debug, Deserialize)]
pub struct UpdateProblemRequest {
    pub title: String,
    pub statement_md: String,
    pub starter_code: Option<String>,
    pub time_limit_ms: i32,
    pub memory_limit_mb: i32,
    /// `None` = bez limitu.
    #[serde(default)]
    pub max_submissions_per_user: Option<i32>,
    /// `None` lub pusta lista = dziedzicz języki z grupy.
    #[serde(default)]
    pub allowed_languages: Option<Vec<String>>,
    /// Punktacja grup testów; `None` = bez zmian.
    #[serde(default)]
    pub groups: Option<Vec<UpdateTestGroup>>,
    /// Udostępnienie w publicznej bazie zadań ćwiczeniowców; `None` = bez zmian.
    #[serde(default)]
    pub is_shared: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateTestGroup {
    pub id: i64,
    pub name: String,
    pub points: i32,
}

/// Payload `PATCH /api/admin/problems/:problem_id/visibility`.
#[derive(Debug, Deserialize)]
pub struct SetProblemVisibilityRequest {
    pub is_shared: bool,
}

/// Odpowiedź `POST /api/admin/problems/:problem_id/rejudge`.
#[derive(Debug, Serialize)]
pub struct RejudgeResponse {
    pub problem_id: i32,
    pub rejudged_count: usize,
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
                diagnostic: None,
            },
            TestRunOutcome {
                status: SubmissionStatus::Ok,
                execution_time_ms: Some(15),
                memory_kb: Some(1024),
                diagnostic: None,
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
                diagnostic: None,
            },
            TestRunOutcome {
                status: SubmissionStatus::WrongAnswer,
                execution_time_ms: Some(3),
                memory_kb: Some(472),
                diagnostic: None,
            },
            TestRunOutcome {
                status: SubmissionStatus::TimeLimitExceeded,
                execution_time_ms: Some(1100),
                memory_kb: Some(512),
                diagnostic: None,
            },
        ];
        let summary_mixed = aggregate_test_outcomes(&mixed);
        assert_eq!(summary_mixed.status, SubmissionStatus::WrongAnswer);
        assert_eq!(summary_mixed.execution_time_ms, Some(1100));
        assert_eq!(summary_mixed.memory_kb, Some(512));
    }

    #[test]
    fn resolves_and_validates_allowed_languages() {
        let norm = normalize_allowed_languages(&[
            "cpp20".into(),
            "python3".into(),
            "cpp20".into(),
        ])
        .unwrap();
        assert_eq!(norm, vec!["cpp20", "python3"]);
        assert!(normalize_allowed_languages(&[]).is_err());
        assert!(normalize_allowed_languages(&["brainfuck".into()]).is_err());

        // c_unit zawsze wymusza C17
        assert_eq!(
            resolve_effective_languages("c_unit", Some(&["python3".into()]), Some(&["cpp20".into()])),
            vec!["c17"]
        );
        // Nadpisanie na poziomie zadania ma priorytet nad grupą
        assert_eq!(
            resolve_effective_languages("cpp_io", Some(&["python3".into()]), Some(&["cpp20".into(), "c17".into()])),
            vec!["python3"]
        );
        // Brak nadpisania -> dziedziczenie z grupy
        assert_eq!(
            resolve_effective_languages("cpp_io", None, Some(&["c17".into()])),
            vec!["c17"]
        );
        // Brak grupy -> domyślne 4 języki
        assert_eq!(
            resolve_effective_languages("cpp_io", None, None),
            vec!["cpp20", "cpp17", "c17", "python3"]
        );
    }
}
