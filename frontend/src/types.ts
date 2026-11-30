export type VerdictStatus =
  | "PENDING"
  | "RUNNING"
  | "OK"
  | "WA"
  | "TLE"
  | "MLE"
  | "RE"
  | "CE"
  | "SE";

export type EvalMode = "cpp_io" | "c_unit" | string;

export interface HealthResponse {
  status: "ok" | "degraded";
  service: string;
  stage: string;
  checks: {
    postgres: string;
    redis: string;
  };
}

export interface ProblemSummary {
  id: number;
  slug: string;
  title: string;
  eval_mode: EvalMode;
  has_custom_checker: boolean;
  time_limit_ms: number;
  memory_limit_kb: number;
  test_count: number;
}

export interface ProblemTestCaseInfo {
  id: number;
  ordinal: number;
  name: string;
  is_sample: boolean;
  sample_input?: string;
  sample_output?: string;
}

export interface ProblemDetail {
  id: number;
  slug: string;
  title: string;
  statement: string;
  eval_mode: EvalMode;
  has_custom_checker: boolean;
  starter_code: string;
  time_limit_ms: number;
  memory_limit_kb: number;
  test_cases: ProblemTestCaseInfo[];
}

export interface TestResult {
  test_case_id: number;
  ordinal: number;
  test_name: string;
  status: VerdictStatus;
  execution_time_ms: number | null;
  memory_kb: number | null;
  diagnostic?: string;
}

export interface SubmissionSummary {
  id: number;
  problem_id: number;
  problem_title: string;
  status: VerdictStatus;
  execution_time_ms: number | null;
  memory_kb: number | null;
  created_at: string;
}

export interface SubmissionDetail {
  id: number;
  problem_id: number;
  status: VerdictStatus;
  execution_time_ms: number | null;
  memory_kb: number | null;
  compiler_output: string | null;
  created_at: string;
  test_results: TestResult[];
}

export interface CreateSubmissionResponse {
  id: number;
  status: VerdictStatus;
}
