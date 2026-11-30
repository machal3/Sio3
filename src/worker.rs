use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::PgPool;
use tokio::process::Command;
use tracing::{error, info, warn};

const ISOLATE_BIN: &str = "/usr/local/bin/isolate";
const GPP_BIN: &str = "/usr/bin/g++";
const BOX_ID: &str = "0";
const QUEUE_NAME: &str = "judge_queue";
const MAX_COMPILER_OUTPUT_BYTES: usize = 65_536;

#[derive(Debug)]
struct JudgeResult {
    status: &'static str,
    time_ms: Option<i32>,
    memory_kb: Option<i32>,
    compiler_output: Option<String>,
}

pub async fn run_worker_loop(db: PgPool, redis_client: redis::Client, base_dir: PathBuf) {
    let run_dir = base_dir.join(".run");
    if let Err(err) = tokio::fs::create_dir_all(&run_dir).await {
        error!("Failed to create worker runtime directory {:?}: {}", run_dir, err);
    }

    info!("Worker started, waiting for submissions on '{}'...", QUEUE_NAME);

    loop {
        let config = redis::AsyncConnectionConfig::new()
            .set_response_timeout(Duration::from_secs(86_400 * 365));

        let mut conn = match redis_client
            .get_multiplexed_async_connection_with_config(&config)
            .await
        {
            Ok(c) => c,
            Err(err) => {
                error!("Worker failed to connect to Redis: {}. Retrying in 2s...", err);
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };

        loop {
            let popped: Result<Option<(String, i32)>, redis::RedisError> = redis::cmd("BRPOP")
                .arg(QUEUE_NAME)
                .arg(0)
                .query_async(&mut conn)
                .await;

            match popped {
                Ok(Some((_queue, submission_id))) => {
                    info!(submission_id, "Dequeued submission for judging");
                    process_submission(&db, submission_id, &base_dir, &run_dir).await;
                }
                Ok(None) => continue,
                Err(err) => {
                    warn!("Redis BRPOP error: {}. Reconnecting...", err);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    break;
                }
            }
        }
    }
}

async fn process_submission(db: &PgPool, submission_id: i32, base_dir: &Path, run_dir: &Path) {
    let row = match sqlx::query!(
        r#"
        UPDATE submissions
        SET status = 'RUNNING'
        WHERE id = $1
        RETURNING problem_id, source_code
        "#,
        submission_id
    )
    .fetch_optional(db)
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => {
            warn!(submission_id, "Submission not found in database, skipping");
            return;
        }
        Err(err) => {
            error!(submission_id, "Failed to mark submission RUNNING: {}", err);
            return;
        }
    };

    let compile_meta_path = run_dir.join("box0_compile.meta");
    let run_meta_path = run_dir.join("box0_run.meta");

    let eval_res = evaluate_in_sandbox(
        row.problem_id,
        &row.source_code,
        base_dir,
        &compile_meta_path,
        &run_meta_path,
    )
    .await;

    // Always clean up isolate box and temporary meta files regardless of outcome
    cleanup_box().await;
    let _ = tokio::fs::remove_file(&compile_meta_path).await;
    let _ = tokio::fs::remove_file(&run_meta_path).await;

    let final_result = match eval_res {
        Ok(res) => res,
        Err(err) => {
            error!(submission_id, "Sandbox evaluation error: {}", err);
            JudgeResult {
                status: "RE",
                time_ms: None,
                memory_kb: None,
                compiler_output: Some(format!("Internal judge error: {}", err)),
            }
        }
    };

    info!(
        submission_id,
        verdict = final_result.status,
        time_ms = ?final_result.time_ms,
        memory_kb = ?final_result.memory_kb,
        "Finished judging submission"
    );

    if let Err(err) = sqlx::query!(
        r#"
        UPDATE submissions
        SET status = $1,
            time_ms = $2,
            memory_kb = $3,
            compiler_output = $4
        WHERE id = $5
        "#,
        final_result.status,
        final_result.time_ms,
        final_result.memory_kb,
        final_result.compiler_output,
        submission_id
    )
    .execute(db)
    .await
    {
        error!(submission_id, "Failed to persist submission result: {}", err);
    }
}

async fn evaluate_in_sandbox(
    problem_id: i32,
    source_code: &str,
    base_dir: &Path,
    compile_meta_path: &Path,
    run_meta_path: &Path,
) -> Result<JudgeResult, String> {
    let problem_dir = base_dir.join("problems").join(problem_id.to_string());
    let test_in_src = problem_dir.join("1.in");
    let expected_out_src = problem_dir.join("1.out");

    if !tokio::fs::try_exists(&test_in_src).await.unwrap_or(false)
        || !tokio::fs::try_exists(&expected_out_src).await.unwrap_or(false)
    {
        return Err(format!(
            "Test files 1.in / 1.out not found for problem {}",
            problem_id
        ));
    }

    // 1. Clean and initialize sandbox for compilation
    cleanup_box().await;
    let compile_box_root = init_box().await?;
    let compile_box_dir = compile_box_root.join("box");

    let src_path = compile_box_dir.join("main.cpp");
    tokio::fs::write(&src_path, source_code.as_bytes())
        .await
        .map_err(|e| format!("Failed to write main.cpp: {}", e))?;
    tokio::fs::set_permissions(&src_path, std::fs::Permissions::from_mode(0o644))
        .await
        .map_err(|e| format!("Failed to chmod main.cpp: {}", e))?;

    let _ = tokio::fs::remove_file(compile_meta_path).await;

    // 2. Compile inside isolate (--time=10.0s, 512MB -> --cg-mem=524288, --processes=16)
    let compile_status = Command::new(ISOLATE_BIN)
        .arg("--cg")
        .arg(format!("--box-id={}", BOX_ID))
        .arg("--processes=16")
        .arg("--time=10.0")
        .arg("--wall-time=20.0")
        .arg("--cg-mem=524288")
        .arg("--env=PATH=/usr/local/bin:/usr/bin:/bin")
        .arg("--stderr=compile.err")
        .arg(format!("--meta={}", compile_meta_path.display()))
        .arg("--run")
        .arg("--")
        .arg(GPP_BIN)
        .arg("-O2")
        .arg("-std=c++20")
        .arg("main.cpp")
        .arg("-o")
        .arg("main")
        .output()
        .await
        .map_err(|e| format!("Failed to invoke isolate for compilation: {}", e))?;

    let compile_meta = read_meta_file(compile_meta_path).await.unwrap_or_default();
    let compiler_stderr = read_truncated_utf8(&compile_box_dir.join("compile.err")).await;
    let compiled_bin_path = compile_box_dir.join("main");
    let binary_exists = tokio::fs::try_exists(&compiled_bin_path)
        .await
        .unwrap_or(false);

    let compile_failed = !compile_status.status.success()
        || compile_meta.contains_key("status")
        || compile_meta.get("exitcode").map(String::as_str) != Some("0")
        || !binary_exists;

    if compile_failed {
        let msg = if !compiler_stderr.trim().is_empty() {
            compiler_stderr
        } else if let Some(m) = compile_meta.get("message") {
            format!("Compilation failed: {}", m)
        } else {
            "Compilation failed".to_string()
        };
        return Ok(JudgeResult {
            status: "CE",
            time_ms: None,
            memory_kb: None,
            compiler_output: Some(msg),
        });
    }

    let compiler_warnings = if compiler_stderr.trim().is_empty() {
        None
    } else {
        Some(compiler_stderr)
    };

    // Read compiled binary into memory and re-initialize a fresh cgroup box
    // so cgroup v2 memory.peak (cg-mem) reflects only ./main, not g++.
    let compiled_binary = tokio::fs::read(&compiled_bin_path)
        .await
        .map_err(|e| format!("Failed to read compiled binary: {}", e))?;

    cleanup_box().await;
    let run_box_root = init_box().await?;
    let run_box_dir = run_box_root.join("box");

    let run_bin_path = run_box_dir.join("main");
    tokio::fs::write(&run_bin_path, &compiled_binary)
        .await
        .map_err(|e| format!("Failed to write binary to execution box: {}", e))?;
    tokio::fs::set_permissions(&run_bin_path, std::fs::Permissions::from_mode(0o755))
        .await
        .map_err(|e| format!("Failed to chmod binary: {}", e))?;

    let box_test_in = run_box_dir.join("test.in");
    tokio::fs::copy(&test_in_src, &box_test_in)
        .await
        .map_err(|e| format!("Failed to copy test.in: {}", e))?;
    tokio::fs::set_permissions(&box_test_in, std::fs::Permissions::from_mode(0o644))
        .await
        .map_err(|e| format!("Failed to chmod test.in: {}", e))?;

    let _ = tokio::fs::remove_file(run_meta_path).await;

    // 3. Execute ./main inside isolate
    let _run_output = Command::new(ISOLATE_BIN)
        .arg("--cg")
        .arg(format!("--box-id={}", BOX_ID))
        .arg("--time=1.0")
        .arg("--wall-time=2.0")
        .arg("--cg-mem=262144")
        .arg("--stdin=test.in")
        .arg("--stdout=test.out")
        .arg("--stderr=test.err")
        .arg(format!("--meta={}", run_meta_path.display()))
        .arg("--run")
        .arg("--")
        .arg("./main")
        .output()
        .await
        .map_err(|e| format!("Failed to invoke isolate for execution: {}", e))?;

    let run_meta = read_meta_file(run_meta_path).await?;
    let time_ms = parse_time_ms(&run_meta);
    let memory_kb = parse_memory_kb(&run_meta);

    if let Some(non_ok_verdict) = classify_runtime_verdict(&run_meta) {
        return Ok(JudgeResult {
            status: non_ok_verdict,
            time_ms,
            memory_kb,
            compiler_output: compiler_warnings,
        });
    }

    // 4. Compare stdout with expected output after trimming trailing whitespace
    let actual_out = tokio::fs::read_to_string(run_box_dir.join("test.out"))
        .await
        .unwrap_or_default();
    let expected_out = tokio::fs::read_to_string(&expected_out_src)
        .await
        .map_err(|e| format!("Failed to read expected output: {}", e))?;

    let verdict = if normalize_output(&actual_out) == normalize_output(&expected_out) {
        "OK"
    } else {
        "WA"
    };

    Ok(JudgeResult {
        status: verdict,
        time_ms,
        memory_kb,
        compiler_output: compiler_warnings,
    })
}

async fn init_box() -> Result<PathBuf, String> {
    let out = Command::new(ISOLATE_BIN)
        .arg("--cg")
        .arg(format!("--box-id={}", BOX_ID))
        .arg("--init")
        .output()
        .await
        .map_err(|e| format!("Failed to run isolate --init: {}", e))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("isolate --init failed: {}", stderr.trim()));
    }

    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path_str.is_empty() {
        return Err("isolate --init returned empty box path".to_string());
    }
    Ok(PathBuf::from(path_str))
}

async fn cleanup_box() {
    let _ = Command::new(ISOLATE_BIN)
        .arg("--cg")
        .arg(format!("--box-id={}", BOX_ID))
        .arg("--cleanup")
        .output()
        .await;
}

async fn read_meta_file(path: &Path) -> Result<HashMap<String, String>, String> {
    let content = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| format!("Failed to read meta file {:?}: {}", path, e))?;
    Ok(parse_meta(&content))
}

fn parse_meta(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn parse_time_ms(meta: &HashMap<String, String>) -> Option<i32> {
    meta.get("time")
        .and_then(|s| s.parse::<f64>().ok())
        .map(|secs| (secs * 1000.0).round() as i32)
}

fn parse_memory_kb(meta: &HashMap<String, String>) -> Option<i32> {
    meta.get("cg-mem")
        .or_else(|| meta.get("max-rss"))
        .and_then(|s| s.parse::<i32>().ok())
}

fn classify_runtime_verdict(meta: &HashMap<String, String>) -> Option<&'static str> {
    if meta.get("cg-oom-killed").map(String::as_str) == Some("1") {
        return Some("MLE");
    }
    if let Some(status) = meta.get("status").map(String::as_str) {
        return match status {
            "TO" => Some("TLE"),
            _ => Some("RE"),
        };
    }
    if meta.get("exitcode").map(String::as_str) != Some("0") {
        return Some("RE");
    }
    None
}

fn normalize_output(s: &str) -> String {
    s.lines()
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string()
}

async fn read_truncated_utf8(path: &Path) -> String {
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let slice = if bytes.len() > MAX_COMPILER_OUTPUT_BYTES {
                &bytes[..MAX_COMPILER_OUTPUT_BYTES]
            } else {
                &bytes[..]
            };
            String::from_utf8_lossy(slice).into_owned()
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_verdicts() {
        let mle_meta = parse_meta("time:0.120\nstatus:SG\nexitsig:9\ncg-oom-killed:1\ncg-mem:262144\n");
        assert_eq!(classify_runtime_verdict(&mle_meta), Some("MLE"));

        let tle_meta = parse_meta("time:1.050\nstatus:TO\ncg-mem:1024\n");
        assert_eq!(classify_runtime_verdict(&tle_meta), Some("TLE"));

        let re_meta = parse_meta("time:0.003\nstatus:RE\nexitcode:1\ncg-mem:512\n");
        assert_eq!(classify_runtime_verdict(&re_meta), Some("RE"));

        let ok_meta = parse_meta("time:0.002\nexitcode:0\ncg-mem:468\n");
        assert_eq!(classify_runtime_verdict(&ok_meta), None);
        assert_eq!(parse_time_ms(&ok_meta), Some(2));
        assert_eq!(parse_memory_kb(&ok_meta), Some(468));
    }

    #[test]
    fn test_normalize_output() {
        assert_eq!(normalize_output("5\n"), "5");
        assert_eq!(normalize_output("5   \r\n\n"), "5");
        assert_eq!(normalize_output("1 2  \n3 4 \n\n"), "1 2\n3 4");
    }
}
