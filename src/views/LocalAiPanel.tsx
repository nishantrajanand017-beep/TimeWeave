import { useEffect, useState } from "react";
import type { AiSettings, AiStatus, ModelInfo } from "../contracts/records";
import { call, toCommandError } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";

const POLL_MS = 4_000;

function sizeLabel(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${String(Math.round(bytes / 1e6))} MB`;
}

function ModelSelect({
  label,
  value,
  models,
  preferEmbedding,
  disabled,
  onChange,
}: {
  label: string;
  value: string;
  models: ModelInfo[];
  preferEmbedding: boolean;
  disabled: boolean;
  onChange: (name: string) => void;
}) {
  const sorted = [...models].sort(
    (a, b) =>
      Number(b.embedding === preferEmbedding) - Number(a.embedding === preferEmbedding) ||
      a.name.localeCompare(b.name),
  );
  const installed = models.some(
    (m) => m.name === value || m.name === `${value}:latest` || `${m.name}:latest` === value,
  );
  return (
    <label className="ai-model-field">
      <span>{label}</span>
      <select
        className="input"
        value={value}
        disabled={disabled}
        onChange={(e) => {
          onChange(e.target.value);
        }}
      >
        {!installed && <option value={value}>{value} (not installed)</option>}
        {sorted.map((m) => (
          <option key={m.name} value={m.name}>
            {m.name} · {sizeLabel(m.size_bytes)}
            {m.embedding === preferEmbedding
              ? ""
              : preferEmbedding
                ? " · not an embedding model"
                : " · embedding model"}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Settings → Local AI. Off by default; only Ollama on this computer is used. */
export function LocalAiPanel() {
  const [loaded, reload] = useAsync(() => call("get_ai_status"), []);
  const [override, setOverride] = useState<AiStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmRebuild, setConfirmRebuild] = useState(false);
  const status = override ?? (loaded.status === "ok" ? loaded.data : null);
  const indexing =
    status !== null &&
    status.settings.enabled &&
    (status.index.working || status.index.embedded < status.index.documents);

  // While indexing, refresh progress now and then.
  useEffect(() => {
    if (!indexing) return;
    const id = window.setInterval(() => {
      setOverride(null);
      reload();
    }, POLL_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [indexing, reload]);

  async function apply(action: () => Promise<AiStatus>) {
    setBusy(true);
    setError(null);
    try {
      setOverride(await action());
    } catch (e: unknown) {
      setError(toCommandError(e).message);
    } finally {
      setBusy(false);
    }
  }
  const save = (settings: AiSettings) => apply(() => call("set_ai_settings", { settings }));

  return (
    <div className="panel" aria-labelledby="ai-title">
      <h2 className="panel-title" id="ai-title">
        Local AI (Ollama)
      </h2>
      <p className="muted">
        Summaries, questions and search by meaning use a model running on this computer through
        Ollama. Activity is never sent anywhere else, and there is no online fallback. The app works
        without it.
      </p>
      {loaded.status === "loading" && !status && <p className="muted">Checking Ollama…</p>}
      {loaded.status === "error" && !status && (
        <p className="inline-notice" role="alert">
          {loaded.error.message}
        </p>
      )}
      {status && (
        <>
          <dl className="definition-list ai-status">
            <dt>Ollama</dt>
            <dd>
              {status.running
                ? `Running (version ${status.version ?? "?"}) at ${status.settings.endpoint}`
                : status.installed
                  ? "Installed but not running. Start Ollama from the Start menu."
                  : "Not installed. Install it from ollama.com, then come back."}
            </dd>
            <dt>Local AI</dt>
            <dd>{status.settings.enabled ? "On" : "Off"}</dd>
            {status.settings.enabled && (
              <>
                <dt>Index</dt>
                <dd>
                  {status.index.embedded.toLocaleString()} of{" "}
                  {status.index.documents.toLocaleString()} texts ready for search by meaning
                  {status.index.working ? " · working…" : ""}
                </dd>
              </>
            )}
          </dl>
          {status.index.last_error && status.settings.enabled && (
            <p className="inline-notice" role="status">
              Indexing paused: {status.index.last_error}
            </p>
          )}
          {status.running && status.models.length === 0 && (
            <p className="inline-notice" role="status">
              No models are installed. In a terminal run <code>ollama pull nomic-embed-text</code>{" "}
              and <code>ollama pull llama3.2:3b</code>.
            </p>
          )}
          {status.running && status.models.length > 0 && (
            <div className="ai-models">
              <ModelSelect
                label="Model for search by meaning (embeddings)"
                value={status.settings.embedding_model}
                models={status.models}
                preferEmbedding
                disabled={busy}
                onChange={(name) => {
                  void save({ ...status.settings, embedding_model: name });
                }}
              />
              <ModelSelect
                label="Model for summaries and answers"
                value={status.settings.language_model}
                models={status.models}
                preferEmbedding={false}
                disabled={busy}
                onChange={(name) => {
                  void save({ ...status.settings, language_model: name });
                }}
              />
            </div>
          )}
          <div className="view-actions browser-actions">
            <button
              type="button"
              className={status.settings.enabled ? "button" : "button button-primary"}
              disabled={busy}
              onClick={() => {
                void save({ ...status.settings, enabled: !status.settings.enabled });
              }}
            >
              {status.settings.enabled ? "Turn off local AI" : "Turn on local AI"}
            </button>
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => {
                setOverride(null);
                reload();
              }}
            >
              Check again
            </button>
            {status.settings.enabled &&
              (confirmRebuild ? (
                <>
                  <span className="muted">Recompute every text for search by meaning?</span>
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    onClick={() => {
                      setConfirmRebuild(false);
                      void apply(() => call("rebuild_ai_index"));
                    }}
                  >
                    Rebuild
                  </button>
                  <button
                    type="button"
                    className="button"
                    onClick={() => {
                      setConfirmRebuild(false);
                    }}
                  >
                    Cancel
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="button"
                  disabled={busy}
                  onClick={() => {
                    setConfirmRebuild(true);
                  }}
                >
                  Rebuild index
                </button>
              ))}
          </div>
          <p className="muted panel-footnote">
            When on, window and page titles are turned into search vectors in the background by the
            local model and stored in the app's database. Turning AI off stops this; deleting
            activity also deletes its vectors.
          </p>
        </>
      )}
      {error && (
        <p className="inline-notice" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
