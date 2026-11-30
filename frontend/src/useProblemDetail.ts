import { useEffect, useState } from "react";
import { fetchProblemDetail } from "./api";
import type { ProblemDetail } from "./types";

type LoadResult = { id: number; problem: ProblemDetail; error?: never } |
  { id: number; error: string; problem?: never };

export function useProblemDetail(id: number): { problem?: ProblemDetail; error?: string } {
  const [result, setResult] = useState<LoadResult>();
  const valid = Number.isSafeInteger(id) && id > 0;

  useEffect(() => {
    if (!valid) return;
    const controller = new AbortController();
    fetchProblemDetail(id, controller.signal).then(problem => {
      if (!controller.signal.aborted) setResult({ id, problem });
    }).catch(error => {
      if (!controller.signal.aborted) setResult({ id, error: error.message });
    });
    return () => controller.abort();
  }, [id, valid]);

  if (!valid) return { error: "Niepoprawny identyfikator zadania." };
  return result?.id === id ? result : {};
}
