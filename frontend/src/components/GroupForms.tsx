import { useState, type FormEvent } from "react";
import { createGroup, uploadProblem } from "../api";
import type { GroupProblem, GroupTaskCategory } from "../types";

type Props =
  | { kind: "group"; onCreated: (slug: string) => void }
  | { kind: "problem"; groupId: number; categories: GroupTaskCategory[]; onCreated: (problem: GroupProblem) => void };

export function GroupForm(props: Props) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      if (props.kind === "group") props.onCreated((await createGroup(data)).slug);
      else props.onCreated(await uploadProblem(props.groupId, data));
    } catch (err) { setError(err instanceof Error ? err.message : "Błąd zapisu."); }
    finally { setBusy(false); }
  }

  return <form onSubmit={submit} className="group-panel admin-form max-w-2xl">
    {props.kind === "group" ? <>
      <label>Nazwa grupy<input name="name" maxLength={255} required /></label>
      <label>Slug<input name="slug" placeholder="aisd-2026" maxLength={100}
        pattern="[a-z0-9]+(-[a-z0-9]+)*" required /></label>
      <label>Opis<textarea name="description" rows={3} /></label>
      <label className="!flex items-center gap-2"><input type="checkbox" name="is_public" defaultChecked />Grupa publiczna</label>
    </> : <>
      <label>Tytuł zadania<input name="title" required /></label>
      <label>Kategoria zadania
        <select name="category_id" defaultValue="" required>
          <option value="" disabled>Wybierz kategorię</option>
          {props.categories.map(category => <option key={category.id} value={category.id}>{category.name}</option>)}
        </select>
      </label>
      <label>Treść zadania (Markdown)<textarea name="statement_md" required rows={6} /></label>
      <div className="grid grid-cols-2 gap-4">
        <label>Limit czasu (ms)<input name="time_limit_ms" type="number" required min={100} max={30000} defaultValue={1000} /></label>
        <label>Limit pamięci (MiB)<input name="memory_limit_mb" type="number" required min={4} max={2048} defaultValue={256} /></label>
      </div>
      <label>Paczka testów (.zip)<input name="tests_zip" type="file" required accept=".zip" /></label>
      <p className="text-xs">Dodaj pary 1.in i 1.out, 2.in i 2.out itd. Pierwsza para będzie przykładem widocznym w zadaniu. Limit ZIP wynosi 64 MiB.</p>
    </>}
    {error && <p role="alert">{error}</p>}
    <button className="action" disabled={busy}>{busy ? "Zapisywanie…" : props.kind === "group" ? "Utwórz grupę" : "Dodaj zadanie"}</button>
  </form>;
}
