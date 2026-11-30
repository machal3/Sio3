export type VerdictStatus =
  | "PENDING"
  | "QUEUED"
  | "RUNNING"
  | "OK"
  | "WA"
  | "TLE"
  | "MLE"
  | "RE"
  | "CE"
  | "SE"
  | string;

export type EvalMode = "cpp_io" | "c_unit" | string;

export interface HealthResponse {
  status: "ok" | "degraded";
  service: string;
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
  max_points: number;
}

export interface ProblemTestCaseInfo {
  id: number;
  ordinal: number;
  test_order: number;
  name: string;
  points: number;
  is_sample: boolean;
  sample_input?: string;
  sample_output?: string;
}

export interface ProblemDetail {
  id: number;
  slug: string;
  title: string;
  statement: string;
  statement_md: string;
  eval_mode: EvalMode;
  has_custom_checker: boolean;
  starter_code: string;
  time_limit_ms: number;
  memory_limit_kb: number;
  max_points: number;
  test_cases: ProblemTestCaseInfo[];
}

export interface TestResult {
  test_case_id: number;
  ordinal: number;
  test_order: number;
  test_name: string;
  status: VerdictStatus;
  execution_time_ms: number | null;
  time_ms: number | null;
  memory_kb: number | null;
  points: number;
  max_points: number;
  diagnostic?: string;
}

export interface SubmissionSummary {
  id: number;
  problem_id: number;
  problem_title: string;
  group_id: number | null;
  group_slug: string | null;
  group_name: string | null;
  status: VerdictStatus;
  execution_time_ms: number | null;
  time_ms: number | null;
  memory_kb: number | null;
  score: number | null;
  max_score: number | null;
  created_at: string;
}

export interface SubmissionDetail {
  id: number;
  problem_id: number;
  problem_title: string;
  group_id: number | null;
  group_slug: string | null;
  group_name: string | null;
  problem_slug: string;
  problem_eval_mode: EvalMode;
  problem_time_limit_ms: number;
  problem_memory_limit_kb: number;
  source_code: string;
  status: VerdictStatus;
  execution_time_ms: number | null;
  time_ms: number | null;
  memory_kb: number | null;
  score: number | null;
  max_score: number | null;
  compiler_output: string | null;
  created_at: string;
  test_results: TestResult[];
  submission_results: TestResult[];
}

export interface CreateSubmissionResponse {
  group_id: number | null;
  id: number;
  status: VerdictStatus;
}

export interface Group {
  id: number;
  slug: string;
  name: string;
  description: string;
  is_public: boolean;
}

export interface GroupSummary extends Group {
  problem_count: number;
}

export interface GroupTaskCategory {
  id: number;
  name: string;
}

export interface GroupTaskOrganization {
  category_id: number;
  due_date: string | null;
}

export interface GroupProblem extends ProblemSummary, GroupTaskOrganization {}

export interface GroupDetail extends Group {
  problems: GroupProblem[];
  categories: GroupTaskCategory[];
}
