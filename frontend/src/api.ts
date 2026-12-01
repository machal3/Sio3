import type {
  AdminUser,
  BankProblem,
  BulkGroupTasksAction,
  CreatedUserCredentials,
  CurrentUser,
  GroupMember,
  ProblemTests,
  CreateSubmissionResponse,
  DeleteGroupTaskCategoryResponse,
  GroupDetail,
  GroupProblem,
  GroupSummary,
  GroupTaskCategory,
  GroupTaskOrganization,
  HealthResponse,
  ProblemDetail,
  ProblemSummary,
  SubmissionDetail,
  SubmissionSummary,
  UpdateGroupPayload,
  UpdateProblemPayload,
} from "./types";

/** Sesja żyje w ciasteczku HttpOnly — przy 401 prosimy AccountAccess o ponowne sprawdzenie /api/auth/me. */
function notifyIfSessionEnded(res: Response) {
  if (res.status === 401) window.dispatchEvent(new Event("session-ended"));
}

async function parseJsonOrError<T>(res: Response): Promise<T> {
  if (!res.ok) {
    let message = `Błąd HTTP ${res.status}`;
    try {
      const errBody = (await res.json()) as { error?: string };
      if (errBody.error) {
        message = errBody.error;
      }
    } catch {
      // Ignorujemy błąd parsowania ciała błędu
    }
    throw new Error(message);
  }
  if (
    !res.headers
      .get("content-type")
      ?.toLowerCase()
      .includes("application/json")
  ) {
    throw new Error(
      "Serwer zwrócił stronę HTML zamiast odpowiedzi API. Sprawdź, czy uruchomiono aktualną wersję serwera i czy proxy kieruje /api do backendu."
    );
  }
  return (await res.json()) as T;
}

export async function fetchHealth(
  signal?: AbortSignal
): Promise<HealthResponse> {
  const res = await fetch("/api/health", { signal });
  if (!res.ok && res.status !== 503) {
    throw new Error(`HTTP ${res.status}`);
  }
  return (await res.json()) as HealthResponse;
}

export async function fetchAllProblems(
  signal?: AbortSignal
): Promise<ProblemSummary[]> {
  const res = await fetch("/api/problems", { signal });
  return parseJsonOrError<ProblemSummary[]>(res);
}

export async function fetchProblemDetail(
  id: number,
  signal?: AbortSignal
): Promise<ProblemDetail> {
  const res = await fetch(`/api/problems/${id}`, {
    signal,
  });
  return parseJsonOrError<ProblemDetail>(res);
}

export async function fetchSubmissions(
  problemId?: number,
  limit = 50,
  signal?: AbortSignal,
  groupId?: number
): Promise<SubmissionSummary[]> {
  const params = new URLSearchParams({ limit: String(limit) });
  if (problemId !== undefined) {
    params.set("problem_id", String(problemId));
  }
  if (groupId !== undefined) {
    params.set("group_id", String(groupId));
  }
  const res = await fetch(`/api/submissions?${params.toString()}`, {
    signal,
  });
  return parseJsonOrError<SubmissionSummary[]>(res);
}

export async function fetchSubmissionDetail(
  id: number,
  signal?: AbortSignal
): Promise<SubmissionDetail> {
  const res = await fetch(`/api/submissions/${id}`, {
    signal,
  });
  return parseJsonOrError<SubmissionDetail>(res);
}

export async function submitSolution(
  problemId: number,
  sourceCode: string,
  groupId?: number,
  language?: string
): Promise<CreateSubmissionResponse> {
  const res = await fetch("/api/submit", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      problem_id: problemId,
      source_code: sourceCode,
      group_id: groupId,
      language,
    }),
  });
  return parseJsonOrError<CreateSubmissionResponse>(res);
}

export async function fetchMe(signal?: AbortSignal) {
  return parseJsonOrError<CurrentUser | null>(
    await fetch("/api/auth/me", { signal })
  );
}

export async function login(username: string, password: string) {
  return parseJsonOrError<CurrentUser>(
    await fetch("/api/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ username, password }),
    })
  );
}

export async function logout() {
  await fetch("/api/auth/logout", { method: "POST" });
}

export async function fetchGroups(signal: AbortSignal) {
  return parseJsonOrError<GroupSummary[]>(
    await fetch("/api/groups", { signal })
  );
}

// Ostatnie odpowiedzi grupy i rankingu: przy przełączaniu zakładek strona pokazuje je od razu,
// a świeże dane dociąga w tle. Czyszczone przy zmianie użytkownika (wyniki są per konto).
const lastGroup = new Map<string, GroupDetail>();
const lastRanking = new Map<string, GroupRanking>();

export function peekGroup(slug: string) {
  return lastGroup.get(slug);
}

export function peekGroupRanking(slug: string, category: string) {
  return lastRanking.get(`${slug}?${category}`);
}

export function clearGroupCache() {
  lastGroup.clear();
  lastRanking.clear();
}

export async function fetchGroup(slug: string, signal: AbortSignal) {
  const group = await parseJsonOrError<GroupDetail>(
    await fetch(`/api/groups/${encodeURIComponent(slug)}`, {
        signal,
    })
  );
  lastGroup.set(slug, group);
  return group;
}

async function adminRequest<T>(
  method: "GET" | "POST" | "PATCH" | "DELETE",
  path: string,
  body?: FormData | string,
  signal?: AbortSignal
) {
  const headers: Record<string, string> =
    typeof body === "string" ? { "Content-Type": "application/json" } : {};
  const res = await fetch(`/api/admin/${path}`, {
    method,
    headers,
    body,
    signal,
  });
  notifyIfSessionEnded(res);
  if (res.status === 204) return undefined as T;
  return parseJsonOrError<T>(res);
}

export function fetchBankProblems(signal?: AbortSignal) {
  return adminRequest<BankProblem[]>("GET", "problems", undefined, signal);
}

export function createBankProblem(data: FormData) {
  return adminRequest<BankProblem>("POST", "problems", data);
}

export function setProblemVisibility(problemId: number, isShared: boolean) {
  return adminRequest<BankProblem>(
    "PATCH",
    `problems/${problemId}/visibility`,
    JSON.stringify({ is_shared: isShared })
  );
}

export function copyProblemToBank(problemId: number) {
  return adminRequest<BankProblem>("POST", `problems/${problemId}/copy`);
}

export function createGroup(data: FormData) {
  const rawLangs = data.getAll("allowed_languages").map(String).filter(Boolean);
  return adminRequest<GroupSummary>(
    "POST",
    "groups",
    JSON.stringify({
      name: data.get("name"),
      slug: data.get("slug"),
      description: data.get("description"),
      is_public: data.has("is_public"),
      allowed_languages: rawLangs.length > 0 ? rawLangs : undefined,
    })
  );
}

export function updateGroup(groupId: number, payload: UpdateGroupPayload) {
  return adminRequest<GroupSummary>(
    "PATCH",
    `groups/${groupId}`,
    JSON.stringify(payload)
  );
}

export function deleteGroup(groupId: number) {
  return adminRequest<{ deleted: boolean }>("DELETE", `groups/${groupId}`);
}

export function uploadProblem(groupId: number, data: FormData) {
  return adminRequest<GroupProblem>(
    "POST",
    `groups/${groupId}/problems`,
    data
  );
}

export function attachProblemToGroup(
  groupId: number,
  payload: {
    problem_id: number;
    category_id?: number;
    due_date?: string | null;
    display_order?: number;
  }
) {
  return adminRequest<GroupProblem>(
    "POST",
    `groups/${groupId}/attach-problem`,
    JSON.stringify(payload)
  );
}

export function detachProblemFromGroup(groupId: number, problemId: number) {
  return adminRequest<{ detached: boolean; problem_id: number }>(
    "DELETE",
    `groups/${groupId}/problems/${problemId}`
  );
}

export function bulkUpdateGroupTasks(
  groupId: number,
  action: BulkGroupTasksAction
) {
  return adminRequest<Record<string, unknown>>(
    "POST",
    `groups/${groupId}/tasks/bulk`,
    JSON.stringify(action)
  );
}

export function updateProblem(
  problemId: number,
  payload: UpdateProblemPayload
) {
  return adminRequest<ProblemSummary>(
    "PATCH",
    `problems/${problemId}`,
    JSON.stringify(payload)
  );
}

export function deleteProblemPermanently(problemId: number) {
  return adminRequest<{ deleted: boolean; id: number }>(
    "DELETE",
    `problems/${problemId}`
  );
}

export function rejudgeProblem(problemId: number) {
  return adminRequest<{ rejudged_count: number }>(
    "POST",
    `problems/${problemId}/rejudge`
  );
}

export function createGroupTaskCategory(groupId: number, name: string) {
  return adminRequest<GroupTaskCategory>(
    "POST",
    `groups/${groupId}/categories`,
    JSON.stringify({ name })
  );
}

export function reorderGroupTaskCategories(
  groupId: number,
  orderedCategoryIds: number[]
) {
  return adminRequest<GroupTaskCategory[]>(
    "POST",
    `groups/${groupId}/categories/reorder`,
    JSON.stringify({ ordered_category_ids: orderedCategoryIds })
  );
}

export function renameGroupTaskCategory(
  groupId: number,
  categoryId: number,
  name: string
) {
  return adminRequest<GroupTaskCategory>(
    "PATCH",
    `groups/${groupId}/categories/${categoryId}`,
    JSON.stringify({ name })
  );
}

export function deleteGroupTaskCategory(
  groupId: number,
  categoryId: number,
  options?: { removeTasks?: boolean; targetCategoryId?: number }
) {
  const params = new URLSearchParams();
  if (options?.removeTasks) {
    params.set("remove_tasks", "true");
  }
  if (options?.targetCategoryId !== undefined) {
    params.set("target_category_id", String(options.targetCategoryId));
  }
  const qs = params.toString();
  return adminRequest<DeleteGroupTaskCategoryResponse>(
    "DELETE",
    `groups/${groupId}/categories/${categoryId}${qs ? `?${qs}` : ""}`
  );
}

export function updateGroupTask(
  groupId: number,
  problemId: number,
  organization: GroupTaskOrganization
) {
  return adminRequest<GroupTaskOrganization>(
    "POST",
    `groups/${groupId}/problems/${problemId}/organization`,
    JSON.stringify(organization)
  );
}

export function listUsers() {
  return adminRequest<AdminUser[]>("GET", "users");
}

export function createUsers(usernames: string[], groupId?: number) {
  return adminRequest<{
    created: CreatedUserCredentials[];
    skipped: string[];
    added_to_group?: number;
  }>("POST", "users", JSON.stringify({ usernames, group_id: groupId ?? null }));
}

export function listGroupMembers(groupId: number) {
  return adminRequest<GroupMember[]>("GET", `groups/${groupId}/members`);
}

export function addGroupMembers(groupId: number, usernames: string[]) {
  return adminRequest<{
    added: string[];
    already_members: string[];
    unknown: string[];
    members: GroupMember[];
  }>("POST", `groups/${groupId}/members`, JSON.stringify({ usernames }));
}

export function removeGroupMember(groupId: number, userId: number) {
  return adminRequest<void>("DELETE", `groups/${groupId}/members/${userId}`);
}

export function resetUserPassword(id: number) {
  return adminRequest<CreatedUserCredentials>(
    "POST",
    `users/${id}/reset-password`
  );
}

export function setUserInstructor(id: number, isInstructor: boolean) {
  return adminRequest<AdminUser>(
    "PATCH",
    `users/${id}`,
    JSON.stringify({ is_instructor: isInstructor })
  );
}

export function deleteUser(id: number) {
  return adminRequest<void>("DELETE", `users/${id}`);
}

export function fetchProblemTests(problemId: number) {
  return adminRequest<ProblemTests>("GET", `problems/${problemId}/tests`);
}

export function createTest(problemId: number, data: FormData) {
  return adminRequest<ProblemTests>("POST", `problems/${problemId}/tests`, data);
}

export function updateTest(problemId: number, testId: number, data: FormData) {
  return adminRequest<ProblemTests>("PATCH", `problems/${problemId}/tests/${testId}`, data);
}

export function deleteTest(problemId: number, testId: number) {
  return adminRequest<ProblemTests>("DELETE", `problems/${problemId}/tests/${testId}`);
}

export function fetchTestContent(problemId: number, testId: number) {
  return adminRequest<{ input: string | null; output: string | null }>(
    "GET",
    `problems/${problemId}/tests/${testId}/content`
  );
}

export function testDownloadUrl(problemId: number, testId: number, kind: "in" | "out") {
  return `/api/admin/problems/${problemId}/tests/${testId}/download/${kind}`;
}

export function createTestGroup(
  problemId: number,
  group: { number: number; name: string; points: number }
) {
  return adminRequest<ProblemTests>(
    "POST",
    `problems/${problemId}/groups`,
    JSON.stringify(group)
  );
}

export function updateTestGroup(
  problemId: number,
  groupId: number,
  group: { name: string; points: number }
) {
  return adminRequest<ProblemTests>(
    "PATCH",
    `problems/${problemId}/groups/${groupId}`,
    JSON.stringify(group)
  );
}

export function deleteTestGroup(problemId: number, groupId: number) {
  return adminRequest<ProblemTests>("DELETE", `problems/${problemId}/groups/${groupId}`);
}

export interface RankingPreferences {
  hide_username: boolean;
  hide_points: boolean;
}

export interface GroupRanking {
  preferences: RankingPreferences | null;
  entries: {
    place: number;
    username: string | null;
    total: number | null;
    scores: Record<string, number> | null;
  }[];
}

export async function fetchGroupRanking(slug: string, category: string, signal?: AbortSignal) {
  const params = category ? `?category_id=${encodeURIComponent(category)}` : "";
  const res = await fetch(`/api/groups/${encodeURIComponent(slug)}/ranking${params}`, { signal });
  const ranking = await parseJsonOrError<GroupRanking>(res);
  lastRanking.set(`${slug}?${category}`, ranking);
  return ranking;
}

export async function saveRankingPreferences(slug: string, preferences: RankingPreferences) {
  const res = await fetch(`/api/groups/${encodeURIComponent(slug)}/ranking`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(preferences),
  });
  notifyIfSessionEnded(res);
  if (!res.ok) await parseJsonOrError(res);
}
