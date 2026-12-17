import { type SubmitEvent, useState } from "react";
import { ViewHeader } from "../components/ViewHeader";
import type { PrivacyRuleRecord, RuleKind } from "../contracts/records";
import { call, toCommandError } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";
import { useCommand } from "../lib/useCommand";

export function PrivacyView() {
  const rules = useCommand("get_privacy_rules");
  const [userRules, reload] = useAsync(() => call("list_privacy_rules"), []);
  const [notice, setNotice] = useState<string | null>(null);

  async function act(action: () => Promise<unknown>) {
    try {
      await action();
      setNotice(null);
      reload();
    } catch (e: unknown) {
      setNotice(toCommandError(e).message);
    }
  }

  const ofKind = (kind: RuleKind) =>
    userRules.status === "ok" ? userRules.data.filter((r) => r.kind === kind) : [];

  return (
    <section className="view">
      <ViewHeader
        title="Privacy"
        description="Rules that apply to every version of this application, and the controls you set."
      />
      <div className="panel">
        <h2 className="panel-title">Permanent rules</h2>
        {rules.status === "loading" && <p className="muted">Loading…</p>}
        {rules.status === "error" && <p className="inline-notice">{rules.error.message}</p>}
        {rules.status === "ok" && (
          <ul className="rule-list">
            {rules.data.map((rule) => (
              <li key={rule.id}>{rule.text}</li>
            ))}
          </ul>
        )}
      </div>

      {notice && (
        <p className="inline-notice" role="alert">
          {notice}
        </p>
      )}
      {userRules.status === "error" && (
        <p className="inline-notice" role="alert">
          {userRules.error.message}
        </p>
      )}

      <FolderPanel
        title="Monitored folders"
        empty="No folders are monitored. File activity is only observed in folders you add here; file contents are never read."
        addLabel="Add folder…"
        rules={ofKind("watch_folder")}
        onAdd={() => act(() => call("approve_folder"))}
        onToggle={(r) => act(() => call("set_folder_enabled", { id: r.id, enabled: !r.enabled }))}
        onRemove={(r) => act(() => call("remove_privacy_rule", { id: r.id }))}
      />
      <FolderPanel
        title="Excluded folders"
        empty="No exclusions. Exclude a subfolder of a monitored folder to ignore it."
        addLabel="Exclude a subfolder…"
        rules={ofKind("exclude_folder")}
        onAdd={() => act(() => call("exclude_folder"))}
        onToggle={(r) => act(() => call("set_folder_enabled", { id: r.id, enabled: !r.enabled }))}
        onRemove={(r) => act(() => call("remove_privacy_rule", { id: r.id }))}
      />
      <ExclusionPanel
        title="Excluded applications"
        kind="exclude_app"
        placeholder="example.exe"
        hint="Windows of these programs are never recorded. Enter the executable name."
        rules={ofKind("exclude_app")}
        onAdd={(value) => act(() => call("add_exclusion", { kind: "exclude_app", value }))}
        onRemove={(r) => act(() => call("remove_privacy_rule", { id: r.id }))}
      />
      <ExclusionPanel
        title="Excluded window titles"
        kind="exclude_title"
        placeholder="Keyword"
        hint="Windows whose title contains one of these words are never recorded. Private and incognito browser windows are always excluded."
        rules={ofKind("exclude_title")}
        onAdd={(value) => act(() => call("add_exclusion", { kind: "exclude_title", value }))}
        onRemove={(r) => act(() => call("remove_privacy_rule", { id: r.id }))}
      />
    </section>
  );
}

interface FolderPanelProps {
  title: string;
  empty: string;
  addLabel: string;
  rules: PrivacyRuleRecord[];
  onAdd: () => Promise<void>;
  onToggle: (rule: PrivacyRuleRecord) => Promise<void>;
  onRemove: (rule: PrivacyRuleRecord) => Promise<void>;
}

function FolderPanel({
  title,
  empty,
  addLabel,
  rules,
  onAdd,
  onToggle,
  onRemove,
}: FolderPanelProps) {
  return (
    <div className="panel">
      <div className="panel-heading">
        <h2 className="panel-title">{title}</h2>
        <button type="button" className="button" onClick={() => void onAdd()}>
          {addLabel}
        </button>
      </div>
      {rules.length === 0 ? (
        <p className="muted">{empty}</p>
      ) : (
        <ul className="item-list" aria-label={title}>
          {rules.map((r) => (
            <li key={r.id} className="item-row">
              <span className="truncate mono" title={r.value}>
                {r.value}
              </span>
              <span className="badge" data-availability={r.enabled ? "ready" : "disabled"}>
                {r.enabled ? "Active" : "Paused"}
              </span>
              <button type="button" className="button" onClick={() => void onToggle(r)}>
                {r.enabled ? "Pause" : "Resume"}
              </button>
              <button type="button" className="button" onClick={() => void onRemove(r)}>
                Remove
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

interface ExclusionPanelProps {
  title: string;
  kind: "exclude_app" | "exclude_title";
  placeholder: string;
  hint: string;
  rules: PrivacyRuleRecord[];
  onAdd: (value: string) => Promise<void>;
  onRemove: (rule: PrivacyRuleRecord) => Promise<void>;
}

function ExclusionPanel({
  title,
  kind,
  placeholder,
  hint,
  rules,
  onAdd,
  onRemove,
}: ExclusionPanelProps) {
  const [value, setValue] = useState("");

  async function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    await onAdd(value.trim());
    setValue("");
  }

  return (
    <div className="panel">
      <h2 className="panel-title">{title}</h2>
      <p className="muted">{hint}</p>
      <form
        className="inline-form"
        onSubmit={(e) => {
          void submit(e);
        }}
      >
        <input
          className="input"
          aria-label={`Add ${title.toLowerCase()}`}
          name={kind}
          placeholder={placeholder}
          maxLength={kind === "exclude_app" ? 260 : 200}
          value={value}
          onChange={(e) => {
            setValue(e.target.value);
          }}
        />
        <button type="submit" className="button" disabled={value.trim() === ""}>
          Add
        </button>
      </form>
      {rules.length > 0 && (
        <ul className="item-list" aria-label={title}>
          {rules.map((r) => (
            <li key={r.id} className="item-row">
              <span className="truncate mono">{r.value}</span>
              <button type="button" className="button" onClick={() => void onRemove(r)}>
                Remove
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
