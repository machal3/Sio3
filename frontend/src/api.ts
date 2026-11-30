import type {
  CreateSubmissionResponse,
  HealthResponse,
  ProblemDetail,
  ProblemSummary,
  SubmissionDetail,
  SubmissionSummary,
} from "./types";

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
  return (await res.json()) as T;
}

export async function fetchHealth(signal?: AbortSignal): Promise<HealthResponse> {
  const res = await fetch("/api/health", { signal });
  return (await res.json()) as HealthResponse;
}

export async function fetchProblems(signal?: AbortSignal): Promise<ProblemSummary[]> {
  const res = await fetch("/api/problems", { signal });
  return parseJsonOrError<ProblemSummary[]>(res);
}

export async function fetchProblemDetail(
  id: number,
  signal?: AbortSignal
): Promise<ProblemDetail> {
  const res = await fetch(`/api/problems/${id}`, { signal });
  return parseJsonOrError<ProblemDetail>(res);
}

export async function fetchSubmissions(
  problemId?: number,
  limit = 15,
  signal?: AbortSignal
): Promise<SubmissionSummary[]> {
  const params = new URLSearchParams({ limit: String(limit) });
  if (problemId !== undefined) {
    params.set("problem_id", String(problemId));
  }
  const res = await fetch(`/api/submissions?${params.toString()}`, { signal });
  return parseJsonOrError<SubmissionSummary[]>(res);
}

export async function fetchSubmissionDetail(
  id: number,
  signal?: AbortSignal
): Promise<SubmissionDetail> {
  const res = await fetch(`/api/submissions/${id}`, { signal });
  return parseJsonOrError<SubmissionDetail>(res);
}

export async function submitSolution(
  problemId: number,
  sourceCode: string
): Promise<CreateSubmissionResponse> {
  const res = await fetch("/api/submissions", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      problem_id: problemId,
      source_code: sourceCode,
    }),
  });
  return parseJsonOrError<CreateSubmissionResponse>(res);
}
