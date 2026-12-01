//! Punktacja zero-jedynkowa: punkty mają grupy testów (podzadania); grupa daje pełne punkty tylko,
//! gdy wszystkie jej testy są OK. Po pierwszym niezaliczonym teście reszta grupy nie jest uruchamiana.

use std::collections::BTreeMap;

use anyhow::Result;
use sqlx::PgConnection;

use crate::models::SubmissionStatus;

/// Punkty za pojedynczy test, liczone względem punktów całej grupy: OK → wszystkie, inaczej 0.
pub fn test_points(status: &str, group_points: i32) -> i32 {
    if status == SubmissionStatus::Ok.as_str() {
        group_points
    } else {
        0
    }
}

/// Wynik zgłoszenia: suma po grupach z minimum punktów testów w grupie.
pub fn total_score(results: impl IntoIterator<Item = (i32, i32)>) -> i32 {
    let mut groups: BTreeMap<i32, i32> = BTreeMap::new();
    for (group, points) in results {
        groups
            .entry(group)
            .and_modify(|min| *min = (*min).min(points))
            .or_insert(points);
    }
    groups.values().sum()
}

/// Przelicza punkty, werdykt, czas i pamięć zakończonych zgłoszeń zadania na podstawie zapisanych
/// wyników testów — po zmianie punktacji, limitu czasu albo zestawu testów. Testów nie uruchamia ponownie.
pub async fn rescore_problem(conn: &mut PgConnection, problem_id: i32) -> Result<u64> {
    #[derive(sqlx::FromRow)]
    struct Row {
        result_id: i64,
        submission_id: i64,
        status: String,
        execution_time_ms: Option<i32>,
        memory_kb: Option<i32>,
        group_number: i32,
        group_points: i32,
    }

    let rows = sqlx::query_as::<_, Row>(
        r#"
        SELECT str.id AS result_id, str.submission_id, str.status, str.execution_time_ms,
               str.memory_kb, tg.number AS group_number, tg.points AS group_points
        FROM submission_test_results str
        JOIN submissions s ON s.id = str.submission_id
        JOIN test_cases tc ON tc.id = str.test_case_id
        JOIN test_groups tg ON tg.id = tc.group_id
        WHERE s.problem_id = $1 AND s.status NOT IN ('PENDING', 'RUNNING', 'SE')
        ORDER BY str.submission_id, tc.ordinal
        "#,
    )
    .bind(problem_id)
    .fetch_all(&mut *conn)
    .await?;

    let max_score: i32 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(points), 0)::int4 FROM test_groups WHERE problem_id = $1",
    )
    .bind(problem_id)
    .fetch_one(&mut *conn)
    .await?;

    let mut ids = Vec::with_capacity(rows.len());
    let mut points = Vec::with_capacity(rows.len());
    let mut max_points = Vec::with_capacity(rows.len());
    let mut group_numbers = Vec::with_capacity(rows.len());
    let mut per_submission: BTreeMap<i64, Vec<(&Row, i32)>> = BTreeMap::new();
    for r in &rows {
        let p = test_points(&r.status, r.group_points);
        ids.push(r.result_id);
        points.push(p);
        max_points.push(r.group_points);
        group_numbers.push(r.group_number);
        per_submission.entry(r.submission_id).or_default().push((r, p));
    }

    sqlx::query(
        r#"
        UPDATE submission_test_results str
        SET points = u.points, max_points = u.max_points, group_number = u.group_number
        FROM UNNEST($1::int8[], $2::int4[], $3::int4[], $4::int4[]) AS u(id, points, max_points, group_number)
        WHERE str.id = u.id
        "#,
    )
    .bind(&ids)
    .bind(&points)
    .bind(&max_points)
    .bind(&group_numbers)
    .execute(&mut *conn)
    .await?;

    let mut sub_ids = Vec::new();
    let mut scores = Vec::new();
    let mut statuses = Vec::new();
    let mut times = Vec::new();
    let mut memories = Vec::new();
    for (id, results) in per_submission {
        sub_ids.push(id);
        scores.push(total_score(results.iter().map(|(r, p)| (r.group_number, *p))));
        // Jak `aggregate_test_outcomes`: pierwszy niezaliczony test (wg kolejności) wyznacza werdykt.
        statuses.push(
            results
                .iter()
                .map(|(r, _)| r.status.as_str())
                .find(|s| *s != SubmissionStatus::Ok.as_str())
                .unwrap_or(SubmissionStatus::Ok.as_str())
                .to_string(),
        );
        times.push(results.iter().filter_map(|(r, _)| r.execution_time_ms).max());
        memories.push(results.iter().filter_map(|(r, _)| r.memory_kb).max());
    }
    sqlx::query(
        r#"
        UPDATE submissions s
        SET score = u.score, max_score = $3, status = u.status,
            execution_time_ms = u.time_ms, memory_kb = u.memory_kb
        FROM UNNEST($1::int8[], $2::int4[], $4::text[], $5::int4[], $6::int4[])
            AS u(id, score, status, time_ms, memory_kb)
        WHERE s.id = u.id
        "#,
    )
    .bind(&sub_ids)
    .bind(&scores)
    .bind(max_score)
    .bind(&statuses)
    .bind(&times)
    .bind(&memories)
    .execute(&mut *conn)
    .await?;

    // Błąd kompilacji: 0 pkt, ale maksimum musi odpowiadać nowej punktacji.
    sqlx::query("UPDATE submissions SET max_score = $2 WHERE problem_id = $1 AND status = 'CE'")
        .bind(problem_id)
        .bind(max_score)
        .execute(&mut *conn)
        .await?;

    Ok(sub_ids.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_points_are_all_or_nothing() {
        assert_eq!(test_points("OK", 20), 20);
        assert_eq!(test_points("WA", 20), 0);
        assert_eq!(test_points("TLE", 20), 0);
        assert_eq!(test_points("OK", 0), 0);
    }

    #[test]
    fn group_score_is_minimum_of_tests() {
        // Grupa 1: wszystkie OK → 20; grupa 2: jeden WA → 0; grupa 0 (przykłady): 0
        let results = [(1, 20), (1, 20), (2, 30), (2, 0), (0, 0)];
        assert_eq!(total_score(results), 20);
        assert_eq!(total_score([(1, 50), (2, 50)]), 100);
        assert_eq!(total_score(Vec::<(i32, i32)>::new()), 0);
    }
}
