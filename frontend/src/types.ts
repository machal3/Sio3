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
export type LanguageId = "cpp20" | "cpp17" | "c17" | "python3" | string;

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

export interface BankProblem extends ProblemSummary {
  owner_id: number | null;
  owner_username: string | null;
  is_shared: boolean;
  can_edit: boolean;
  group_count: number;
  created_at: string;
}

export interface ProblemTestCaseInfo {
  id: number;
  ordinal: number;
  test_order: number;
  name: string;
  group_number: number;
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
  max_submissions_per_user: number | null;
  allowed_languages?: LanguageId[] | null;
  my_submissions: number;
  owner_id: number | null;
  is_shared: boolean;
  groups: TestGroup[];
  test_cases: ProblemTestCaseInfo[];
}

export interface TestGroup {
  id: number;
  number: number;
  name: string;
  points: number;
  test_count: number;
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
  group_number?: number | null;
}

export interface SubmissionSummary {
  id: number;
  problem_id: number;
  problem_title: string;
  group_id: number | null;
  group_slug: string | null;
  group_name: string | null;
  language?: LanguageId;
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
  language?: LanguageId;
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
  language?: LanguageId;
}

export interface Group {
  id: number;
  slug: string;
  name: string;
  description: string;
  is_public: boolean;
  allowed_languages?: LanguageId[];
}

export interface GroupSummary extends Group {
  problem_count: number;
  owner_id: number | null;
}

export interface GroupTaskCategory {
  id: number;
  name: string;
  display_order?: number;
}

export interface GroupTaskOrganization {
  category_id: number;
  due_date: string | null;
}

export interface GroupProblem extends ProblemSummary, GroupTaskOrganization {
  display_order?: number;
  max_submissions_per_user?: number | null;
  allowed_languages?: LanguageId[] | null;
  is_shared?: boolean;
  can_edit?: boolean;
  user_submission_count?: number;
  user_solved?: boolean;
  user_last_status?: VerdictStatus | null;
  user_best_score?: number | null;
  user_best_submission_id?: number | null;
}

export interface GroupDetail extends Group {
  /** Admin albo ćwiczeniowiec-właściciel grupy. */
  can_manage: boolean;
  problems: GroupProblem[];
  categories: GroupTaskCategory[];
}

export interface DeleteGroupTaskCategoryResponse {
  categories: GroupTaskCategory[];
  moved_to_category_id: number | null;
  affected_tasks: number;
}

export type BulkGroupTasksAction =
  | { action: "move_category"; problem_ids: number[]; category_id: number }
  | { action: "set_due_date"; problem_ids: number[]; due_date: string | null }
  | { action: "detach"; problem_ids: number[] }
  | { action: "delete_permanent"; problem_ids: number[] }
  | { action: "reorder"; ordered_problem_ids: number[] };

export interface UpdateProblemPayload {
  title: string;
  statement_md: string;
  starter_code?: string;
  time_limit_ms: number;
  memory_limit_mb: number;
  max_submissions_per_user: number | null;
  allowed_languages?: LanguageId[] | null;
  groups?: { id: number; name: string; points: number }[];
  is_shared?: boolean;
}

export interface UpdateGroupPayload {
  name: string;
  description: string;
  is_public: boolean;
  allowed_languages?: LanguageId[];
}

export interface CurrentUser {
  id: number;
  username: string;
  is_admin: boolean;
  is_instructor: boolean;
}

export interface AdminUser extends CurrentUser {
  created_at: string;
}

export interface CreatedUserCredentials {
  id: number;
  username: string;
  password: string;
}

export interface AdminTest {
  id: number;
  ordinal: number;
  name: string;
  group_number: number;
  is_sample: boolean;
  input_size: number | null;
  output_size: number | null;
}

export interface ProblemTests {
  groups: TestGroup[];
  tests: AdminTest[];
}

export interface GroupMember {
  id: number;
  username: string;
  is_admin: boolean;
  added_at: string;
}
