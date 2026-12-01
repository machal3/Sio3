import { useCallback, useEffect, useState } from "react";
import { Link, Navigate, Route, Routes, useMatch, useNavigate } from "react-router-dom";
import { clearGroupCache, fetchGroups, fetchHealth } from "./api";
import { GroupForm } from "./components/GroupForms";
import { TopNavbar } from "./components/TopNavbar";
import { solutionPath } from "./navigation";
import { GroupRoute } from "./pages/GroupsPage";
import {
  BankEditProblemRoute,
  BankProblemPreviewPage,
  BankProblemTestsRoute,
  NewBankProblemPage,
  ProblemBankPage,
} from "./pages/ProblemBankPage";
import { ProblemPage } from "./pages/ProblemPage";
import { SubmissionDetailPage } from "./pages/SubmissionDetailPage";
import { SubmissionPanel } from "./pages/SubmissionPanel";
import { SubmissionsListPage } from "./pages/SubmissionsListPage";
import { UsersAdminPage } from "./pages/UsersAdminPage";
import {
  applyAndSaveTheme,
  getInitialTheme,
  setStorageUser,
  type ThemeMode,
} from "./storage";
import type { CurrentUser, GroupSummary, HealthResponse } from "./types";

export function App() {
  const [user, setUser] = useState<CurrentUser | null>(null);
  // Admin i ćwiczeniowiec widzą panel zarządzania; konta użytkowników tylko admin (trasa /users).
  const admin = !!user && (user.is_admin || user.is_instructor);
  const changeUser = useCallback((next: CurrentUser | null) => {
    setStorageUser(next?.id ?? null);
    clearGroupCache();
    setUser(next);
  }, []);
  const navigate = useNavigate();
  const routeGroup = useMatch("/groups/:slug/*")?.params.slug;
  const [lastGroup, setLastGroup] = useState<string>();

  useEffect(() => {
    if (routeGroup) setLastGroup(routeGroup);
  }, [routeGroup]);

  const [groups, setGroups] = useState<GroupSummary[]>([]);
  const [groupsLoading, setGroupsLoading] = useState(true);
  const [groupsStatus, setGroupsStatus] = useState("Ładowanie…");
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const ctrl = new AbortController();
    setGroups([]);
    setGroupsLoading(true);
    setGroupsStatus("Ładowanie…");
    fetchGroups(ctrl.signal)
      .then((items) => {
        if (ctrl.signal.aborted) return;
        setGroups(items);
        setGroupsLoading(false);
        setGroupsStatus(items.length ? "" : "Brak dostępnych grup.");
      })
      .catch((err) => {
        if (!ctrl.signal.aborted) {
          setGroupsLoading(false);
          setGroupsStatus(err.message);
        }
      });
    return () => ctrl.abort();
    // Zależność od konta, nie tylko od roli: student po zalogowaniu widzi też swoje prywatne grupy.
  }, [user?.id, revision]);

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

  const activeGroup =
    routeGroup ??
    groups.find((group) => group.slug === lastGroup)?.slug ??
    groups[0]?.slug;
  const activeGroupObj = groups.find((group) => group.slug === activeGroup);
  const tasksPath = activeGroup
    ? `/groups/${encodeURIComponent(activeGroup)}`
    : undefined;
  const submitPath = solutionPath(activeGroup);
  const submissionsPath = activeGroup
    ? `/groups/${encodeURIComponent(activeGroup)}/submissions`
    : "/submissions";

  const tasksLanding = tasksPath ? (
    <Navigate replace to={tasksPath} />
  ) : (
    <div className="mx-auto w-full max-w-6xl px-4 py-12 sm:px-6" role="status">
      <p className="text-sm text-ink-muted">{groupsStatus}</p>
      {admin && groupsStatus === "Brak dostępnych grup." && (
        <div className="mt-4 flex flex-wrap items-center gap-2.5">
          <Link to="/new-group" className="btn-primary">
            Utwórz pierwszą grupę
          </Link>
          <Link to="/bank" className="btn-secondary">
            Otwórz bazę zadań
          </Link>
        </div>
      )}
    </div>
  );

  return (
    <div className="min-h-dvh flex flex-col bg-canvas text-ink">
      <TopNavbar
        admin={admin}
        user={user}
        onUserChange={changeUser}
        groups={groups}
        tasksPath={tasksPath}
        submitPath={submitPath}
        submissionsPath={submissionsPath}
        health={health}
        healthError={healthError}
        theme={theme}
        onToggleTheme={toggleTheme}
      />

      <main className="flex-1 flex flex-col">
        <Routes key={user ? user.id : "anon"}>
          <Route path="/" element={tasksLanding} />
          {user?.is_admin && (
            <Route
              path="/users"
              element={<UsersAdminPage currentUserId={user.id} />}
            />
          )}
          {admin && user && (
            <>
              <Route
                path="/bank"
                element={
                  <ProblemBankPage
                    user={user}
                    groups={groups}
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route path="/bank/new" element={<NewBankProblemPage />} />
              <Route
                path="/bank/problems/:id"
                element={
                  <BankProblemPreviewPage
                    user={user}
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/bank/problems/:id/edit"
                element={
                  <BankEditProblemRoute
                    onSaved={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/bank/problems/:id/tests"
                element={<BankProblemTestsRoute />}
              />
            </>
          )}
          {admin && (
            <Route
              path="/new-group"
              element={
                <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-8 sm:px-6">
                  <div>
                    <h1 className="text-xl font-semibold tracking-tight">
                      Nowa grupa zajęciowa
                    </h1>
                  </div>
                  <GroupForm
                    kind="group"
                    onCreated={(slug) => {
                      setRevision((value) => value + 1);
                      navigate(`/groups/${encodeURIComponent(slug)}`);
                    }}
                  />
                </section>
              }
            />
          )}
          <Route path="/groups/:slug/ranking" element={<GroupRoute admin={admin} theme={theme} tab="ranking" />} />
          <Route
            path="/groups/:slug"
            element={
              <GroupRoute
                admin={admin}
                theme={theme}
                onGroupsChanged={() => setRevision((v) => v + 1)}
              />
            }
          />
          {admin && (
            <>
              <Route
                path="/groups/:slug/members"
                element={
                  <GroupRoute
                    admin={admin}
                    theme={theme}
                    tab="members"
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/groups/:slug/new-problem"
                element={
                  <GroupRoute
                    admin={admin}
                    theme={theme}
                    tab="new-problem"
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/groups/:slug/problems/:id/edit"
                element={
                  <GroupRoute
                    admin={admin}
                    theme={theme}
                    tab="edit"
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/groups/:slug/problems/:id/tests"
                element={
                  <GroupRoute
                    admin={admin}
                    theme={theme}
                    tab="tests"
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
              <Route
                path="/groups/:slug/settings"
                element={
                  <GroupRoute
                    admin={admin}
                    theme={theme}
                    tab="settings"
                    onGroupsChanged={() => setRevision((v) => v + 1)}
                  />
                }
              />
            </>
          )}
          <Route
            path="/groups/:slug/problems/:id"
            element={
              <GroupRoute
                admin={admin}
                user={user}
                theme={theme}
                onGroupsChanged={() => setRevision((v) => v + 1)}
              />
            }
          />
          <Route
            path="/groups/:slug/submit"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <GroupRoute
                  admin={admin}
                  theme={theme}
                  tab="submit"
                  onGroupsChanged={() => setRevision((v) => v + 1)}
                />
              )
            }
          />
          <Route
            path="/groups/:slug/problems/:id/submit"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <GroupRoute
                  admin={admin}
                  theme={theme}
                  tab="submit"
                  onGroupsChanged={() => setRevision((v) => v + 1)}
                />
              )
            }
          />
          <Route
            path="/submit"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : tasksPath ? (
                <Navigate replace to={submitPath} />
              ) : (
                tasksLanding
              )
            }
          />
          <Route
            path="/problems"
            element={admin ? <Navigate replace to="/bank" /> : tasksLanding}
          />
          <Route
            path="/problems/:id"
            element={<ProblemPage admin={admin} user={user} />}
          />
          <Route
            path="/problems/:id/submit"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <SubmissionPanel theme={theme} />
              )
            }
          />
          <Route
            path="/groups/:slug/submissions"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <SubmissionsListPage
                  loggedIn={Boolean(user)}
                  group={activeGroupObj}
                  groupsLoading={groupsLoading}
                />
              )
            }
          />
          <Route
            path="/submissions"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <SubmissionsListPage
                  loggedIn={Boolean(user)}
                  group={activeGroupObj}
                  groupsLoading={groupsLoading}
                />
              )
            }
          />
          <Route
            path="/submissions/:id"
            element={
              admin ? (
                <Navigate replace to={tasksPath ?? "/"} />
              ) : (
                <SubmissionDetailPage />
              )
            }
          />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </main>
    </div>
  );
}
