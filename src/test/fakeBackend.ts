/**
 * In-memory stand-in for the Tauri backend, for component tests only.
 * Never imported by production code. All records are synthetic fixtures
 * ("Fixture …" names, example paths) and never shown in the real app.
 */

import type { CommandMap, CommandName } from "../contracts/commands";
import type {
  AiStatus,
  GroundedReply,
  ActivityBucket,
  ActivityQuery,
  ActivityRecord,
  AppUsage,
  BrowserEventRecord,
  BrowserStatus,
  CaptureStatus,
  FileEventRecord,
  GraphEdge,
  GraphNode,
  GraphNodeKind,
  KnowledgeGraph,
  PrivacyRuleRecord,
  ProjectRecord,
  ScreenshotRecord,
  SessionSummary,
} from "../contracts/records";
import { CommandError } from "../lib/ipc";

type Handler<K extends CommandName> = (
  args: CommandMap[K]["args"],
) => CommandMap[K]["result"] | Promise<CommandMap[K]["result"]>;

const EMPTY_REPORT = {
  activities: 0,
  sessions: 0,
  app_events: 0,
  applications: 0,
  file_events: 0,
  git_events: 0,
  browser_events: 0,
  screenshots: 0,
};

export class FakeBackend {
  capture: CaptureStatus = {
    state: "stopped",
    since: null,
    last_error: null,
    watched_folders: 0,
    folder_errors: [],
  };
  activities: ActivityRecord[] = [];
  rules: PrivacyRuleRecord[] = [];
  projects: ProjectRecord[] = [];
  browserEvents: BrowserEventRecord[] = [];
  fileEvents: FileEventRecord[] = [];
  screenshots: ScreenshotRecord[] = [];
  browser: BrowserStatus = {
    enabled: false,
    paused: false,
    recording: false,
    extension_id: "fixtureextensionid",
    host_name: "app.digitaltimemachine.browser",
    last_event_at: null,
    last_contact_at: null,
    host_registered: false,
    extension_folder: null,
  };
  ai: AiStatus = {
    settings: {
      enabled: false,
      endpoint: "http://127.0.0.1:11434",
      embedding_model: "nomic-embed-text",
      language_model: "llama3.2:3b",
    },
    installed: true,
    running: true,
    version: "0.0.0-fixture",
    error: null,
    models: [
      {
        name: "nomic-embed-text:latest",
        size_bytes: 274_000_000,
        family: "nomic-bert",
        parameter_size: "137M",
        embedding: true,
      },
      {
        name: "llama3.2:3b",
        size_bytes: 2_000_000_000,
        family: "llama",
        parameter_size: "3.2B",
        embedding: false,
      },
    ],
    embedding_ready: true,
    language_ready: true,
    index: { documents: 0, embedded: 0, working: false, last_error: null },
  };
  /** What `ask_memory` / `summarize_activity` return next (else a reply built from fixtures). */
  nextReply: GroundedReply | null = null;
  /** Make `ask_memory` / `summarize_activity` never answer (a stuck model). */
  stuckModel = false;
  /** Set to make `take_screenshot` fail like a blocked capture. */
  screenshotError: CommandError | null = null;
  calls: { command: CommandName; args: unknown }[] = [];

  /** Same matching rules as the backend (range overlap, case-insensitive text). */
  private matching(f: ActivityQuery, now: number): ActivityRecord[] {
    const terms = (f.text ?? "")
      .toLowerCase()
      .split(/[^\p{L}\p{N}]+/u)
      .filter(Boolean);
    return this.activities.filter((a) => {
      if (f.start != null && f.end != null) {
        if (!(a.started_at < f.end && (a.ended_at ?? now) > f.start)) return false;
      }
      if (f.app_id != null && a.app_id !== f.app_id) return false;
      if (f.project_id != null && a.project_id !== f.project_id) return false;
      if (f.session_id != null && a.session_id !== f.session_id) return false;
      const hay = `${a.app_name} ${a.title}`.toLowerCase();
      return terms.every((t) => hay.includes(t));
    });
  }

  private sessionSummaries(now: number): SessionSummary[] {
    const map = new Map<number, SessionSummary>();
    for (const a of [...this.activities].sort((x, y) => x.started_at - y.started_at)) {
      const end = a.ended_at ?? now;
      const s = map.get(a.session_id) ?? {
        id: a.session_id,
        started_at: a.started_at,
        ended_at: a.ended_at,
        end_reason: a.end_reason,
        activity_count: 0,
        active_ms: 0,
      };
      s.activity_count += 1;
      s.active_ms += end - a.started_at;
      s.ended_at = a.ended_at;
      s.end_reason = a.end_reason;
      map.set(a.session_id, s);
    }
    return [...map.values()];
  }
  private nextId = 100;

  private reply(label: string, filter: ActivityQuery): GroundedReply {
    if (this.nextReply) {
      const r = this.nextReply;
      this.nextReply = null;
      return r;
    }
    const found = this.matching(filter, Date.now());
    return {
      label,
      facts: [`Activities: ${String(found.length)}`],
      references: found.slice(0, 3).map((a) => ({
        kind: "activity",
        activity_id: a.id,
        open_at: a.started_at,
        started_at: a.started_at,
        ended_at: a.ended_at,
        app_name: a.app_name,
        title: a.title,
        duration_ms: (a.ended_at ?? a.started_at) - a.started_at,
        count: 1,
        line: a.title,
      })),
      points: [],
      not_found: found.length === 0,
      warnings: [],
      model: null,
      ai_error: this.ai.settings.enabled ? null : "Local AI is turned off.",
      semantic: null,
      took_ms: 1,
    };
  }

  private transition(from: CaptureStatus["state"][], to: CaptureStatus["state"]) {
    if (!from.includes(this.capture.state)) {
      throw new CommandError({ code: "invalid_input", message: "state: not allowed" });
    }
    this.capture = { ...this.capture, state: to, since: Date.now() };
    return this.capture;
  }

  private handlers: { [K in CommandName]?: Handler<K> } = {
    get_app_info: () => ({
      name: "Digital Time Machine",
      version: "0.0.0-test",
      platform: "test",
      event_schema_version: 2,
    }),
    get_capture_status: () => this.capture,
    start_capture: () => this.transition(["stopped"], "running"),
    pause_capture: () => this.transition(["running"], "paused"),
    resume_capture: () => this.transition(["paused"], "running"),
    stop_capture: () => this.transition(["running", "paused"], "stopped"),
    get_activities: ({ start, end }) =>
      this.activities.filter((a) => a.started_at < end && (a.ended_at ?? Infinity) > start),
    get_file_events: () => [],
    get_applications: () => {
      const seen = new Map<string, string>();
      for (const a of this.activities) seen.set(a.app_id, a.app_name);
      return [...seen].map(([app_id, display_name], i) => ({
        id: i + 1,
        app_id,
        display_name,
        exe_path: null,
        first_seen_at: 0,
      }));
    },
    query_activities: ({ filter, order, after, limit }) => {
      const now = Date.now();
      const sign = order === "oldest" ? 1 : -1;
      const sorted = this.matching(filter, now).sort(
        (a, b) => sign * (a.started_at - b.started_at || a.id - b.id),
      );
      const rest = after
        ? sorted.filter((a) => sign * (a.started_at - after.started_at || a.id - after.id) > 0)
        : sorted;
      const items = rest.slice(0, limit);
      const last = items[items.length - 1];
      return {
        items,
        next_cursor:
          rest.length > limit && last ? { started_at: last.started_at, id: last.id } : null,
      };
    },
    get_activity_buckets: ({ boundaries, filter }) => {
      const now = Date.now();
      const out: ActivityBucket[] = [];
      for (let i = 0; i + 1 < boundaries.length; i++) {
        const start = boundaries[i] ?? 0;
        const end = boundaries[i + 1] ?? 0;
        const apps = new Map<string, { app_id: string; app_name: string; active_ms: number }>();
        let count = 0;
        let total = 0;
        for (const a of this.matching({ ...filter, start, end }, now)) {
          const ms = Math.min(a.ended_at ?? now, end) - Math.max(a.started_at, start);
          if (ms <= 0) continue;
          count += 1;
          total += ms;
          const e = apps.get(a.app_id) ?? { app_id: a.app_id, app_name: a.app_name, active_ms: 0 };
          e.active_ms += ms;
          apps.set(a.app_id, e);
        }
        out.push({
          start,
          end,
          active_ms: total,
          activity_count: count,
          top_apps: [...apps.values()].sort((x, y) => y.active_ms - x.active_ms).slice(0, 3),
        });
      }
      return out;
    },
    get_sessions: ({ start, end }) =>
      this.sessionSummaries(Date.now()).filter(
        (s) => s.started_at < end && (s.ended_at ?? Infinity) > start,
      ),
    get_activity_detail: ({ id }) => {
      const a = this.activities.find((x) => x.id === id);
      if (!a) throw new CommandError({ code: "invalid_input", message: "id: no such activity" });
      const same = this.activities
        .filter((x) => x.session_id === a.session_id)
        .sort((x, y) => x.started_at - y.started_at);
      const i = same.findIndex((x) => x.id === id);
      const session = this.sessionSummaries(Date.now()).find((s) => s.id === a.session_id);
      return {
        activity: a,
        exe_path: null,
        session: session ?? {
          id: a.session_id,
          started_at: a.started_at,
          ended_at: null,
          end_reason: null,
        },
        session_index: i + 1,
        session_count: same.length,
        previous_id: same[i - 1]?.id ?? null,
        next_id: same[i + 1]?.id ?? null,
        file_events: [],
        browser_events: this.browserEvents.filter((b) => b.activity_id === id),
        screenshots: this.screenshots.filter((s) => s.activity_id === id),
      };
    },
    get_analytics: ({ dayEdges, filter }) => {
      // Simple fixture version of the backend calculation (no overlaps in fixtures).
      const now = Date.now();
      const start = dayEdges[0] ?? 0;
      const end = dayEdges[dayEdges.length - 1] ?? 0;
      const days = dayEdges.slice(0, -1).map((s, i) => ({
        start: s,
        end: dayEdges[i + 1] ?? s,
        active_ms: 0,
        hours: Array.from({ length: 24 }, () => 0),
      }));
      const apps = new Map<string, AppUsage>();
      const sessions = new Map<number, { ms: number; started: number }>();
      let active = 0;
      let count = 0;
      for (const a of this.matching({ ...filter, start, end }, now)) {
        const s = Math.max(a.started_at, start);
        const e = Math.min(a.ended_at ?? now, end);
        count += 1;
        if (e <= s) continue;
        active += e - s;
        for (const d of days) {
          const ds = Math.max(s, d.start);
          const de = Math.min(e, d.end);
          if (de <= ds) continue;
          d.active_ms += de - ds;
          const h = Math.min(23, Math.floor((ds - d.start) / 3_600_000));
          d.hours[h] = (d.hours[h] ?? 0) + de - ds;
        }
        const app = apps.get(a.app_id) ?? {
          app_id: a.app_id,
          app_name: a.app_name,
          active_ms: 0,
          activity_count: 0,
          last_seen_at: a.started_at,
        };
        app.active_ms += e - s;
        app.activity_count += 1;
        app.last_seen_at = Math.max(app.last_seen_at, a.started_at);
        apps.set(a.app_id, app);
        const sess = sessions.get(a.session_id) ?? { ms: 0, started: a.started_at };
        sess.ms += e - s;
        sessions.set(a.session_id, sess);
      }
      const edges = [5, 15, 30, 60, 120].map((m) => m * 60_000);
      const bins = [0, ...edges].map((min, i) => ({
        min_ms: min,
        max_ms: edges[i] ?? null,
        sessions: 0,
        latest_session_id: null as number | null,
        latest_started_at: null as number | null,
      }));
      for (const [id, s] of sessions) {
        const bin = bins[edges.filter((e) => e <= s.ms).length];
        if (!bin) continue;
        bin.sessions += 1;
        if (bin.latest_started_at === null || bin.latest_started_at < s.started) {
          bin.latest_started_at = s.started;
          bin.latest_session_id = id;
        }
      }
      return {
        start,
        end,
        totals: {
          active_ms: active,
          in_progress_ms: 0,
          idle_ms: 0,
          overlap_removed_ms: 0,
          activity_count: count,
          session_count: sessions.size,
          app_count: apps.size,
        },
        days,
        apps: [...apps.values()].sort((a, b) => b.active_ms - a.active_ms),
        projects: [{ project_id: null, project_name: null, active_ms: active }],
        domains: [],
        session_bins: bins,
      };
    },
    get_browser_events: ({ start, end }) =>
      this.browserEvents.filter((b) => b.occurred_at >= start && b.occurred_at < end),
    take_screenshot: () => {
      if (this.screenshotError) throw this.screenshotError;
      const shot: ScreenshotRecord = {
        id: this.nextId++,
        captured_at: Date.now(),
        width: 1920,
        height: 1080,
        session_id: null,
        activity_id: null,
        app_name: null,
        title: null,
      };
      this.screenshots = [shot, ...this.screenshots];
      return shot;
    },
    list_screenshots: ({ beforeCapturedAt, beforeId, limit }) =>
      [...this.screenshots]
        .sort((a, b) => b.captured_at - a.captured_at || b.id - a.id)
        .filter(
          (s) =>
            beforeCapturedAt == null ||
            s.captured_at < beforeCapturedAt ||
            (s.captured_at === beforeCapturedAt && s.id < (beforeId ?? 0)),
        )
        .slice(0, limit),
    get_screenshot_image: () => new Uint8Array([0x89, 0x50, 0x4e, 0x47]).buffer,
    delete_screenshot: ({ id }) => {
      if (!this.screenshots.some((s) => s.id === id)) {
        throw new CommandError({ code: "invalid_input", message: "id: no such screenshot" });
      }
      this.screenshots = this.screenshots.filter((s) => s.id !== id);
      return null;
    },
    get_browser_status: () => ({ ...this.browser, recording: this.capture.state === "running" }),
    set_browser_integration: ({ enabled }) => {
      this.browser = {
        ...this.browser,
        enabled,
        paused: enabled && this.browser.paused,
        host_registered: enabled,
      };
      return { ...this.browser, recording: this.capture.state === "running" };
    },
    set_browser_paused: ({ paused }) => {
      if (!this.browser.enabled) {
        throw new CommandError({
          code: "invalid_input",
          message: "paused: turn the browser integration on first",
        });
      }
      this.browser = { ...this.browser, paused };
      return { ...this.browser, recording: this.capture.state === "running" };
    },
    get_ai_status: () => this.ai,
    set_ai_settings: ({ settings }) => {
      this.ai = { ...this.ai, settings };
      return this.ai;
    },
    rebuild_ai_index: () => this.ai,
    search_hybrid: ({ query }) => {
      const now = Date.now();
      const keyword = this.matching({ ...query.filter, text: query.text }, now);
      const ids = new Set(keyword.map((a) => a.id));
      // "Meaning" fixture: titles sharing a word stem of 4+ letters.
      const stem = query.text.toLowerCase().slice(0, 4);
      const similar = this.ai.settings.enabled
        ? this.matching(query.filter, now).filter(
            (a) => !ids.has(a.id) && stem.length === 4 && a.title.toLowerCase().includes(stem),
          )
        : [];
      return {
        hits: [
          ...keyword.map((activity) => ({
            activity,
            keyword: true,
            similarity: null,
            matched_text: null,
          })),
          ...similar.map((activity) => ({
            activity,
            keyword: false,
            similarity: 0.71,
            matched_text: activity.title,
          })),
        ],
        semantic: this.ai.settings.enabled ? "used" : "off",
        notice: null,
        took_ms: 1,
      };
    },
    summarize_activity: ({ request }) =>
      this.stuckModel
        ? new Promise<never>(() => undefined)
        : this.reply(request.label, request.filter),
    ask_memory: ({ request }) =>
      this.stuckModel
        ? new Promise<never>(() => undefined)
        : this.reply(request.label, request.filter),
    get_git_events: () => [],
    get_knowledge_graph: ({ query }): KnowledgeGraph => {
      const now = Date.now();
      const start = query.start ?? null;
      const end = query.end ?? null;
      const search = query.search?.trim().toLowerCase() ?? "";
      const cats = new Set<GraphNodeKind>(query.categories ?? []);
      const inRange = (t: number) => (start === null || t >= start) && (end === null || t < end);

      const acts = this.activities.filter(
        (a) =>
          (start === null || (a.ended_at ?? now) > start || a.started_at >= start) &&
          (end === null || a.started_at < end),
      );
      const brows = this.browserEvents.filter((b) => inRange(b.occurred_at));
      const files = this.fileEvents.filter((f) => inRange(f.occurred_at));
      const watchFolders = this.rules.filter((r) => r.kind === "watch_folder");

      const allNodes = new Map<string, GraphNode>();
      const allEdges: GraphEdge[] = [];

      const counts = {
        applications: new Set(acts.map((a) => a.app_id)).size,
        projects: this.projects.length,
        websites: new Set(brows.map((b) => b.domain)).size,
        pages: brows.filter((b) => !b.url.includes("/search")).length,
        searches: brows.filter((b) => b.url.includes("/search")).length,
        files: new Set(files.map((f) => f.path)).size,
        folders: watchFolders.length,
        sessions: new Set(acts.map((a) => a.session_id)).size,
        activities: acts.length,
      };

      for (const a of acts) {
        allNodes.set(`app:${a.app_id}`, {
          id: `app:${a.app_id}`,
          kind: "application",
          label: a.app_name,
          subtitle: a.app_id,
          app_id: a.app_id,
          timestamp: a.started_at,
          activity_id: null,
          session_id: null,
          project_id: null,
          count: 1,
          active_ms: (a.ended_at ?? now) - a.started_at,
          expandable: true,
          metadata: [{ key: "Executable", value: a.app_id }],
        });
        allNodes.set(`session:${a.session_id}`, {
          id: `session:${a.session_id}`,
          kind: "session",
          label: `Session #${String(a.session_id)}`,
          subtitle: a.end_reason ?? "In progress",
          app_id: null,
          timestamp: a.started_at,
          activity_id: null,
          session_id: a.session_id,
          project_id: null,
          count: 1,
          active_ms: (a.ended_at ?? now) - a.started_at,
          expandable: true,
          metadata: [],
        });
        allNodes.set(`activity:${a.id}`, {
          id: `activity:${a.id}`,
          kind: "activity",
          label: a.title || a.app_name,
          subtitle: a.app_name,
          app_id: a.app_id,
          timestamp: a.started_at,
          activity_id: a.id,
          session_id: a.session_id,
          project_id: a.project_id,
          count: 1,
          active_ms: (a.ended_at ?? now) - a.started_at,
          expandable: true,
          metadata: [{ key: "Application", value: a.app_name }],
        });
        allEdges.push({
          id: `app:${a.app_id}->used_in_session->session:${a.session_id}`,
          source: `app:${a.app_id}`,
          target: `session:${a.session_id}`,
          kind: "used_in_session",
          label: "used in",
          weight: 1,
        });
        allEdges.push({
          id: `session:${a.session_id}->recorded_activity->activity:${a.id}`,
          source: `session:${a.session_id}`,
          target: `activity:${a.id}`,
          kind: "recorded_activity",
          label: "contains",
          weight: 1,
        });
        if (a.project_id !== null) {
          allEdges.push({
            id: `app:${a.app_id}->worked_on_project->project:${a.project_id}`,
            source: `app:${a.app_id}`,
            target: `project:${a.project_id}`,
            kind: "worked_on_project",
            label: "worked on",
            weight: 1,
          });
        }
      }

      for (const p of this.projects) {
        allNodes.set(`project:${p.id}`, {
          id: `project:${p.id}`,
          kind: "project",
          label: p.name,
          subtitle: p.root_path,
          app_id: null,
          timestamp: p.created_at,
          activity_id: null,
          session_id: null,
          project_id: p.id,
          count: 1,
          active_ms: 0,
          expandable: true,
          metadata: [{ key: "Root folder", value: p.root_path }],
        });
      }

      for (const b of brows) {
        allNodes.set(`website:${b.domain}`, {
          id: `website:${b.domain}`,
          kind: "website",
          label: b.domain,
          subtitle: null,
          app_id: null,
          timestamp: b.occurred_at,
          activity_id: b.activity_id,
          session_id: b.session_id,
          project_id: null,
          count: 1,
          active_ms: 0,
          expandable: true,
          metadata: [{ key: "Domain", value: b.domain }],
        });
        const isSearch = b.url.includes("/search");
        const pid = isSearch ? `search:${b.url}|${b.title}` : `page:${b.url}`;
        allNodes.set(pid, {
          id: pid,
          kind: isSearch ? "search" : "page",
          label: b.title || b.url,
          subtitle: b.domain,
          app_id: null,
          timestamp: b.occurred_at,
          activity_id: b.activity_id,
          session_id: b.session_id,
          project_id: null,
          count: 1,
          active_ms: 0,
          expandable: true,
          metadata: [{ key: "Sanitized URL", value: b.url }],
        });
        allEdges.push({
          id: `website:${b.domain}->${isSearch ? "searched_on" : "visited_page"}->${pid}`,
          source: `website:${b.domain}`,
          target: pid,
          kind: isSearch ? "searched_on" : "visited_page",
          label: isSearch ? "searched" : "page",
          weight: 1,
        });
      }

      for (const w of watchFolders) {
        const fid = `folder:${w.value.toLowerCase()}`;
        allNodes.set(fid, {
          id: fid,
          kind: "folder",
          label: w.value.split("/").pop() ?? w.value,
          subtitle: w.value,
          app_id: null,
          timestamp: w.created_at,
          activity_id: null,
          session_id: null,
          project_id: null,
          count: 1,
          active_ms: 0,
          expandable: true,
          metadata: [{ key: "Folder", value: w.value }],
        });
      }

      for (const f of files) {
        const fid = `file:${f.path.toLowerCase()}`;
        allNodes.set(fid, {
          id: fid,
          kind: "file",
          label: f.path.split("/").pop() ?? f.path,
          subtitle: f.change,
          app_id: null,
          timestamp: f.occurred_at,
          activity_id: null,
          session_id: null,
          project_id: f.project_id,
          count: 1,
          active_ms: 0,
          expandable: true,
          metadata: [{ key: "Path", value: f.path }],
        });
        if (f.project_id !== null) {
          allEdges.push({
            id: `project:${f.project_id}->contains_file->${fid}`,
            source: `project:${f.project_id}`,
            target: fid,
            kind: "contains_file",
            label: "file",
            weight: 1,
          });
        }
      }

      let selected = [...allNodes.values()];
      if (query.focus_node_id) {
        const fId = query.focus_node_id;
        const keep = new Set<string>([fId]);
        for (const e of allEdges) {
          if (e.source === fId) keep.add(e.target);
          if (e.target === fId) keep.add(e.source);
        }
        selected = selected.filter((n) => keep.has(n.id));
      } else {
        if (cats.size > 0) {
          const primary = selected.filter((n) => cats.has(n.kind));
          if (primary.length === 0) {
            selected = [];
          } else if (query.include_connected) {
            const keep = new Set(primary.map((n) => n.id));
            for (const e of allEdges) {
              if (keep.has(e.source)) keep.add(e.target);
              if (keep.has(e.target)) keep.add(e.source);
            }
            selected = selected.filter((n) => keep.has(n.id));
          } else {
            selected = primary;
          }
        }
        if (search !== "") {
          const matched = selected.filter(
            (n) =>
              n.label.toLowerCase().includes(search) ||
              (n.subtitle?.toLowerCase().includes(search) ?? false),
          );
          const keep = new Set(matched.map((n) => n.id));
          for (const e of allEdges) {
            if (keep.has(e.source)) keep.add(e.target);
            if (keep.has(e.target)) keep.add(e.source);
          }
          selected = selected.filter((n) => keep.has(n.id));
        }
      }
      const keepIds = new Set(selected.map((n) => n.id));
      return {
        nodes: selected,
        edges: allEdges.filter((e) => keepIds.has(e.source) && keepIds.has(e.target)),
        counts,
        truncated: false,
      };
    },
    get_privacy_rules: () => [{ id: "no_keylogging", text: "Fixture rule text." }],
    list_privacy_rules: () => this.rules,
    add_exclusion: ({ kind, value }) => {
      if (value.includes("\\")) {
        throw new CommandError({ code: "invalid_input", message: "value: not a path" });
      }
      const rule = {
        id: this.nextId++,
        kind,
        value: value.toLowerCase(),
        enabled: true,
        created_at: 0,
      };
      this.rules = [...this.rules, rule];
      return rule;
    },
    remove_privacy_rule: ({ id }) => {
      this.rules = this.rules.filter((r) => r.id !== id);
      return null;
    },
    approve_folder: () => null, // the user cancelled the native dialog
    list_projects: () => this.projects,
    register_project: () => null,
    remove_project: ({ id }) => {
      this.projects = this.projects.filter((p) => p.id !== id);
      return null;
    },
    get_subsystem_status: () => [],
    get_database_info: () => ({
      path: "C:/example/timeline.sqlite3",
      schema_version: 2,
      fts5: true,
      recovered_from: null,
    }),
    get_capture_settings: () => ({
      poll_interval_ms: 1000,
      idle_threshold_secs: 300,
      session_gap_minutes: 10,
    }),
    delete_activity_range: ({ start, end }) => {
      const before = this.activities.length;
      this.activities = this.activities.filter((a) => a.started_at < start || a.started_at >= end);
      return { ...EMPTY_REPORT, activities: before - this.activities.length };
    },
    delete_all_activity: ({ confirmation }) => {
      if (confirmation !== "DELETE ALL") {
        throw new CommandError({ code: "invalid_input", message: "confirmation: type DELETE ALL" });
      }
      const n = this.activities.length;
      this.activities = [];
      return { ...EMPTY_REPORT, activities: n };
    },
  };

  handle = async (command: string, args?: unknown): Promise<unknown> => {
    this.calls.push({ command: command as CommandName, args });
    const handler = this.handlers[command as CommandName] as ((a: unknown) => unknown) | undefined;
    if (!handler) {
      throw new CommandError({ code: "not_implemented", message: `${command} (fake)` });
    }
    return Promise.resolve(handler(args));
  };
}

export function fixtureActivity(overrides: Partial<ActivityRecord>): ActivityRecord {
  return {
    id: 1,
    app_id: "fixture.exe",
    app_name: "Fixture App",
    title: "Fixture window",
    started_at: Date.now() - 60_000,
    ended_at: null,
    end_reason: null,
    session_id: 1,
    project_id: null,
    project_name: null,
    ...overrides,
  };
}
