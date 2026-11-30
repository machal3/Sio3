import type { SubmissionSummary } from "./types";

export function problemPath(problemId: number, groupSlug?: string | null) {
  const prefix = groupSlug ? `/groups/${encodeURIComponent(groupSlug)}` : "";
  return `${prefix}/problems/${problemId}`;
}

export function submissionProblemPath(submission: Pick<SubmissionSummary, "problem_id" | "group_slug">) {
  return problemPath(submission.problem_id, submission.group_slug);
}

export function solutionPath(groupSlug?: string | null, problemId?: number) {
  if (!groupSlug) return problemId ? `${problemPath(problemId)}/submit` : "/submit";
  const path = `/groups/${encodeURIComponent(groupSlug)}/submit`;
  return problemId ? `${path}?problem=${problemId}` : path;
}
