import { useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { ViewHeader } from "../components/ViewHeader";
import type { ProjectRecord } from "../contracts/records";
import { MS_PER_DAY } from "../lib/date";
import { displayTitle, formatDateTime, formatDuration } from "../lib/format";
import { call, toCommandError } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";

const RECENT_DAYS = 30;

export function ProjectsView() {
  const [projects, reload] = useAsync(() => call("list_projects"), []);
  const [selected, setSelected] = useState<number | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  // Removal waits for an in-app confirmation (window.confirm does not block in the WebView).
  const [removing, setRemoving] = useState<ProjectRecord | null>(null);

  async function add() {
    try {
      const created = await call("register_project", { name: null });
      if (created) {
        setNotice(null);
        setSelected(created.id);
        reload();
      }
    } catch (e: unknown) {
      setNotice(toCommandError(e).message);
    }
  }

  async function remove(project: ProjectRecord) {
    setRemoving(null);
    try {
      await call("remove_project", { id: project.id });
      if (selected === project.id) setSelected(null);
      reload();
    } catch (e: unknown) {
      setNotice(toCommandError(e).message);
    }
  }

  const current =
    projects.status === "ok" ? projects.data.find((p) => p.id === selected) : undefined;

  return (
    <section className="view">
      <ViewHeader
        title="Projects"
        description="Activity grouped by project, folder and Git repository."
        actions={
          <button type="button" className="button button-primary" onClick={() => void add()}>
            Add project folder…
          </button>
        }
      />
      {notice && (
        <p className="inline-notice" role="alert">
          {notice}
        </p>
      )}
      {projects.status === "loading" && <p className="muted">Loading…</p>}
      {projects.status === "error" && (
        <p className="inline-notice" role="alert">
          {projects.error.message}
        </p>
      )}
      {projects.status === "ok" && projects.data.length === 0 && (
        <EmptyState title="No projects yet">
          Add a project folder. Window titles that mention it and files changed in approved folders
          inside it are linked to the project. Git branch and commit metadata are read locally; file
          contents are never read.
        </EmptyState>
      )}
      {projects.status === "ok" && projects.data.length > 0 && (
        <div className="panel">
          <table className="table">
            <thead>
              <tr>
                <th scope="col">Project</th>
                <th scope="col">Folder</th>
                <th scope="col">Git</th>
                <th scope="col">Added</th>
                <th scope="col">
                  <span className="visually-hidden">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {projects.data.map((p) => (
                <tr key={p.id} aria-selected={p.id === selected}>
                  <td>
                    <button
                      type="button"
                      className="link-button"
                      onClick={() => {
                        setSelected(p.id === selected ? null : p.id);
                      }}
                    >
                      {p.name}
                    </button>
                  </td>
                  <td className="muted truncate" title={p.root_path}>
                    {p.root_path}
                  </td>
                  <td>{p.git_path ? "Repository" : "—"}</td>
                  <td className="muted nowrap">{formatDateTime(p.created_at)}</td>
                  <td className="row-actions">
                    <button
                      type="button"
                      className="button"
                      onClick={() => {
                        setRemoving(p);
                      }}
                    >
                      Remove
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {removing && (
        <div className="confirm-box" role="alertdialog" aria-label="Confirm project removal">
          <p>
            Remove project &quot;{removing.name}&quot;? Its Git history records are deleted;
            activity and file records are kept.
          </p>
          <div className="inline-form">
            <button
              type="button"
              className="button button-danger"
              onClick={() => void remove(removing)}
            >
              Remove project
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                setRemoving(null);
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      )}
      {current && <ProjectDetail key={current.id} project={current} />}
    </section>
  );
}

function ProjectDetail({ project }: { project: ProjectRecord }) {
  const [detail] = useAsync(async () => {
    const end = Date.now();
    const start = end - RECENT_DAYS * MS_PER_DAY;
    const [git, activities, files] = await Promise.all([
      call("get_git_events", { projectId: project.id, limit: 50 }),
      call("get_activities", { start, end, projectId: project.id, limit: 50 }),
      call("get_file_events", { start, end, projectId: project.id, limit: 50 }),
    ]);
    return { git, activities, files };
  }, [project.id]);

  if (detail.status === "loading") return <p className="muted">Loading…</p>;
  if (detail.status === "error") {
    return (
      <p className="inline-notice" role="alert">
        {detail.error.message}
      </p>
    );
  }
  const { git, activities, files } = detail.data;
  const commits = git.filter((g) => g.kind === "commit");
  const branch = git.find((g) => g.kind === "branch_changed")?.branch;

  return (
    <>
      <div className="panel">
        <h2 className="panel-title">
          {project.name} · Git{branch ? ` · ${branch}` : ""}
        </h2>
        {!project.git_path && <p className="muted">This folder is not a Git repository.</p>}
        {project.git_path && commits.length === 0 && <p className="muted">No commits read yet.</p>}
        {commits.length > 0 && (
          <table className="table">
            <tbody>
              {commits.map((c) => (
                <tr key={c.id}>
                  <td className="mono nowrap">{c.commit_hash?.slice(0, 8)}</td>
                  <td className="truncate">{c.summary}</td>
                  <td className="muted nowrap">
                    {c.committed_at !== null ? formatDateTime(c.committed_at) : ""}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="muted panel-footnote">
          Only commit metadata is stored (hash, time, branch, first line of the message). Code
          changes are not recorded and cannot be reconstructed from this history.
        </p>
      </div>
      <div className="panel">
        <h2 className="panel-title">Recent activity ({RECENT_DAYS} days)</h2>
        {activities.length === 0 ? (
          <p className="muted">No windows linked to this project yet.</p>
        ) : (
          <table className="table">
            <tbody>
              {activities.map((a) => (
                <tr key={a.id}>
                  <td className="muted nowrap">{formatDateTime(a.started_at)}</td>
                  <td className="nowrap">{a.app_name}</td>
                  <td className="truncate">{displayTitle(a.title)}</td>
                  <td className="nowrap">
                    {a.ended_at !== null ? formatDuration(a.ended_at - a.started_at) : "Now"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
      <div className="panel">
        <h2 className="panel-title">Recent file changes ({RECENT_DAYS} days)</h2>
        {files.length === 0 ? (
          <p className="muted">
            No file changes. Files are only observed inside folders approved on the Privacy page.
          </p>
        ) : (
          <table className="table">
            <tbody>
              {files.map((f) => (
                <tr key={f.id}>
                  <td className="muted nowrap">{formatDateTime(f.occurred_at)}</td>
                  <td className="nowrap">{f.change}</td>
                  <td className="truncate mono" title={f.path}>
                    {f.path}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}
