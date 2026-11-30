import { useEffect, useState } from "react";
import { Navigate, Route, Routes, useMatch, useNavigate } from "react-router-dom";
import { fetchGroups, fetchHealth } from "./api";
import { TopNavbar } from "./components/TopNavbar";
import { GroupRoute } from "./pages/GroupsPage";
import { ProblemPage } from "./pages/ProblemPage";
import { SubmissionPanel } from "./pages/SubmissionPanel";
import { solutionPath } from "./navigation";
import { SubmissionDetailPage } from "./pages/SubmissionDetailPage";
import { SubmissionsListPage } from "./pages/SubmissionsListPage";
import {
  applyAndSaveTheme,
  getInitialTheme,
  type ThemeMode,
} from "./storage";
import { GroupForm } from "./components/GroupForms";
import type { GroupSummary, HealthResponse } from "./types";

export function App() {
  const [admin, setAdmin] = useState(false);
  const navigate = useNavigate();
  const routeGroup = useMatch("/groups/:slug/*")?.params.slug;
  const [lastGroup, setLastGroup] = useState<string>();
  useEffect(() => {
    if (routeGroup) setLastGroup(routeGroup);
  }, [routeGroup]);
  const [groups, setGroups] = useState<GroupSummary[]>([]);
  const [groupsStatus, setGroupsStatus] = useState("Ładowanie grup…");
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    const ctrl = new AbortController();
    setGroups([]);
    setGroupsStatus("Ładowanie grup…");
    fetchGroups(ctrl.signal).then(items => {
      if (ctrl.signal.aborted) return;
      setGroups(items);
      setGroupsStatus(items.length ? "" : "Brak dostępnych grup.");
    }).catch(err => {
      if (!ctrl.signal.aborted) setGroupsStatus(err.message);
    });
    return () => ctrl.abort();
  }, [admin, revision]);
  const [theme, setTheme] = useState<ThemeMode>(() => getInitialTheme());
  const [health, setHealth] = useState<HealthResponse | null>(null);
  const [healthError, setHealthError] = useState(false);

  useEffect(() => {
    applyAndSaveTheme(theme);
  }, [theme]);

  useEffect(() => {
    let active = true;
    const check = () => {
      fetchHealth()
        .then((res) => {
          if (!active) return;
          setHealth(res);
          setHealthError(false);
        })
        .catch(() => {
          if (!active) return;
          setHealthError(true);
        });
    };

    check();
    const id = window.setInterval(check, 15000);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, []);

  const toggleTheme = () => {
    setTheme((prev) => (prev === "dark" ? "light" : "dark"));
  };

  const activeGroup = routeGroup
    ?? groups.find(group => group.slug === lastGroup)?.slug
    ?? groups[0]?.slug;
  const tasksPath = activeGroup ? `/groups/${encodeURIComponent(activeGroup)}` : undefined;
  const submitPath = solutionPath(activeGroup);
  const tasksLanding = tasksPath
    ? <Navigate replace to={tasksPath} />
    : <p className="mx-auto max-w-6xl p-6" role="status">{groupsStatus}</p>;

  return (
    <div className="min-h-screen flex flex-col bg-zinc-50 text-zinc-900 dark:bg-zinc-950 dark:text-zinc-100">
      <TopNavbar
        admin={admin}
        onAdminChange={setAdmin}
        groups={groups}
        tasksPath={tasksPath}
        submitPath={submitPath}
        health={health}
        healthError={healthError}
        theme={theme}
        onToggleTheme={toggleTheme}
      />

      <main className="flex-1">
        <Routes key={String(admin)}>
          <Route path="/" element={tasksLanding} />
          {admin && <Route path="/new-group" element={<section className="mx-auto max-w-3xl space-y-4 p-6">
            <h1 className="text-2xl font-bold">Nowa grupa</h1>
            <GroupForm kind="group" onCreated={slug => {
              setRevision(value => value + 1);
              navigate(`/groups/${encodeURIComponent(slug)}`);
            }} />
          </section>} />}
          <Route path="/groups/:slug" element={<GroupRoute admin={admin} theme={theme} />} />
          <Route path="/groups/:slug/problems/:id" element={<GroupRoute admin={admin} theme={theme} />} />
          <Route path="/groups/:slug/submit" element={<GroupRoute admin={admin} theme={theme} submit />} />
          <Route path="/groups/:slug/problems/:id/submit" element={<GroupRoute admin={admin} theme={theme} submit />} />
          <Route path="/submit" element={tasksPath ? <Navigate replace to={submitPath} /> : tasksLanding} />
          <Route path="/problems" element={tasksLanding} />
          <Route
            path="/problems/:id"
            element={<ProblemPage />}
          />
          <Route path="/problems/:id/submit" element={<SubmissionPanel theme={theme} />} />
          <Route path="/submissions" element={<SubmissionsListPage />} />
          <Route path="/submissions/:id" element={<SubmissionDetailPage />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </main>
    </div>
  );
}
