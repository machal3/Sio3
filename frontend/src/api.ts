import type {
  CreateSubmissionResponse,
  HealthResponse,
  GroupSummary,
  GroupDetail,
  GroupProblem,
  GroupTaskCategory,
  GroupTaskOrganization,
  ProblemDetail,
  SubmissionDetail,
  SubmissionSummary,
} from "./types";

export const adminTokenKey = "pw-judge.admin-token";

export function readAdminToken(): string | null {
  try { return localStorage.getItem(adminTokenKey); }
  catch { return null; }
}

function adminHeaders(token = readAdminToken()): Record<string, string> {
  return token ? { "X-Admin-Token": token } : {};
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
  if (!res.headers.get("content-type")?.toLowerCase().includes("application/json")) {
    throw new Error("Serwer zwrócił stronę HTML zamiast odpowiedzi API. Sprawdź, czy uruchomiono aktualną wersję serwera i czy proxy kieruje /api do backendu.");
  }
  return (await res.json()) as T;
}

export async function fetchHealth(signal?: AbortSignal): Promise<HealthResponse> {
  const res = await fetch("/api/health", { signal });
  if (!res.ok && res.status !== 503) {
    throw new Error(`HTTP ${res.status}`);
  }
  return (await res.json()) as HealthResponse;
}

export async function fetchProblemDetail(
  id: number,
  signal?: AbortSignal
): Promise<ProblemDetail> {
  const res = await fetch(`/api/problems/${id}`, { signal, headers: adminHeaders() });
  return parseJsonOrError<ProblemDetail>(res);
}

export async function fetchSubmissions(
  problemId?: number,
  limit = 50,
  signal?: AbortSignal
): Promise<SubmissionSummary[]> {
  const params = new URLSearchParams({ limit: String(limit) });
  if (problemId !== undefined) {
    params.set("problem_id", String(problemId));
  }
  const res = await fetch(`/api/submissions?${params.toString()}`, { signal, headers: adminHeaders() });
  return parseJsonOrError<SubmissionSummary[]>(res);
}

export async function fetchSubmissionDetail(
  id: number,
  signal?: AbortSignal
): Promise<SubmissionDetail> {
  const res = await fetch(`/api/submissions/${id}`, { signal, headers: adminHeaders() });
  return parseJsonOrError<SubmissionDetail>(res);
}

export async function submitSolution(
  problemId: number,
  sourceCode: string,
  groupId?: number
): Promise<CreateSubmissionResponse> {
  const res = await fetch("/api/submit", {
    method: "POST",
    headers: { ...adminHeaders(), "Content-Type": "application/json" },
    body: JSON.stringify({
      problem_id: problemId,
      source_code: sourceCode,
      group_id: groupId,
    }),
  });
  return parseJsonOrError<CreateSubmissionResponse>(res);
}

export async function verifyAdmin(token: string, signal?: AbortSignal) {
  const res = await fetch("/api/admin/session", { headers: adminHeaders(token), signal });
  if (res.status === 401) return false;
  return (await parseJsonOrError<{ authenticated: boolean }>(res)).authenticated;
}

export async function fetchGroups(signal: AbortSignal) {
  return parseJsonOrError<GroupSummary[]>(
    await fetch("/api/groups", { headers: adminHeaders(), signal })
  );
}

export async function fetchGroup(slug: string, signal: AbortSignal) {
  return parseJsonOrError<GroupDetail>(
    await fetch(`/api/groups/${encodeURIComponent(slug)}`, { headers: adminHeaders(), signal })
  );
}

async function adminPost<T>(path: string, body?: FormData | string) {
  const token = readAdminToken();
  const headers = adminHeaders(token);
  if (typeof body === "string") headers["Content-Type"] = "application/json";
  const res = await fetch(`/api/admin/${path}`, { method: "POST", headers, body });
  if (res.status === 401 && token === readAdminToken()) {
    localStorage.removeItem(adminTokenKey);
    window.dispatchEvent(new Event("admin-session-ended"));
  }
  return parseJsonOrError<T>(res);
}

export function createGroup(data: FormData) {
  return adminPost<GroupSummary>("groups", JSON.stringify({
    name: data.get("name"), slug: data.get("slug"), description: data.get("description"),
    is_public: data.has("is_public"),
  }));
}

export function uploadProblem(groupId: number, data: FormData) {
  return adminPost<GroupProblem>(`groups/${groupId}/problems`, data);
}

export function rejudgeProblem(problemId: number) {
  return adminPost<{ rejudged_count: number }>(`problems/${problemId}/rejudge`);
}

export function createGroupTaskCategory(groupId: number, name: string) {
  return adminPost<GroupTaskCategory>(`groups/${groupId}/categories`, JSON.stringify({ name }));
}

export function updateGroupTask(groupId: number, problemId: number, organization: GroupTaskOrganization) {
  return adminPost<GroupTaskOrganization>(
    `groups/${groupId}/problems/${problemId}/organization`, JSON.stringify(organization)
  );
}
