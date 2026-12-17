import { type SubmitEvent, useState } from "react";
import { openReference, type TimelineTarget } from "../app/navigation";
import { EmptyState } from "../components/EmptyState";
import { GroundedReplyView } from "../components/GroundedReply";
import { STOPPED_WAITING, Waiting } from "../components/Waiting";
import { ViewHeader } from "../components/ViewHeader";
import type { GroundedReply, MemoryTurn } from "../contracts/records";
import { call, toCommandError } from "../lib/ipc";
import {
  MEMORY_RANGES,
  type MemoryRangeId,
  memoryRange,
  rangeFromQuestion,
  utcOffsetMinutes,
} from "../lib/memoryRange";
import { useAsync } from "../lib/useAsync";

const MAX_QUESTION = 500;
const EXAMPLES = [
  "What did I work on yesterday?",
  "Which documents did I edit this week?",
  "When did I last open the budget spreadsheet?",
];

interface Turn {
  id: number;
  question: string;
  rangeLabel: string;
  reply: GroundedReply | null;
  error: string | null;
}

type Open = (t: Omit<TimelineTarget, "nonce">) => void;

function answerText(reply: GroundedReply): string {
  return reply.points.map((p) => p.text).join(" ");
}

/**
 * Ask questions about recorded activity. Answers come from the local model
 * and only from records found on this computer; each statement links to the
 * records it mentions. The conversation is kept in memory only.
 */
export function MemoryView({ onOpenTimeline }: { onOpenTimeline: Open }) {
  const [status] = useAsync(() => call("get_ai_status"), []);
  const [question, setQuestion] = useState("");
  const [rangeChoice, setRangeChoice] = useState<"auto" | MemoryRangeId>("auto");
  const [turns, setTurns] = useState<Turn[]>([]);

  const pending = (t: Turn) => t.reply === null && t.error === null;
  // Only a turn still waiting is updated (not one the user stopped).
  const settle = (id: number, change: Partial<Turn>) => {
    setTurns((ts) => ts.map((t) => (t.id === id && pending(t) ? { ...t, ...change } : t)));
  };
  const busy = turns.some(pending);
  const aiOn = status.status === "ok" && status.data.settings.enabled;
  const aiReady = aiOn && status.data.running && status.data.language_ready;

  async function ask(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    const q = question.trim();
    if (q === "" || busy) return;
    const now = new Date();
    const range =
      rangeChoice === "auto"
        ? (rangeFromQuestion(q, now) ?? memoryRange("30d", now))
        : memoryRange(rangeChoice, now);
    const id = Date.now();
    const history: MemoryTurn[] = turns
      .filter((t) => t.reply && !t.reply.not_found)
      .slice(-3)
      .map((t) => ({ question: t.question, answer: t.reply ? answerText(t.reply) : "" }));
    setTurns((ts) => [
      ...ts,
      { id, question: q, rangeLabel: range.label, reply: null, error: null },
    ]);
    setQuestion("");
    try {
      const reply = await call("ask_memory", {
        request: {
          question: q,
          filter: { start: range.start.getTime(), end: range.end.getTime() },
          label: range.label,
          utc_offset_minutes: utcOffsetMinutes(now),
          history,
        },
      });
      settle(id, { reply });
    } catch (e: unknown) {
      settle(id, { error: toCommandError(e).message });
    }
  }

  return (
    <section className="view memory" aria-labelledby="memory-title">
      <ViewHeader
        title="Ask"
        description="Ask about what you did. Answers come from a local model and only from activity recorded on this computer."
      />
      <h2 id="memory-title" className="visually-hidden">
        Ask your history
      </h2>
      {status.status === "ok" && !aiOn && (
        <p className="inline-notice" role="status">
          Local AI is off, so questions show the matching records without a written answer. Turn it
          on in Settings → Local AI.
        </p>
      )}
      {status.status === "ok" && aiOn && !aiReady && (
        <p className="inline-notice" role="status">
          {status.data.running
            ? `The language model ${status.data.settings.language_model} is not installed. Choose another in Settings → Local AI.`
            : "Ollama is not running. Start Ollama, then ask again."}
        </p>
      )}

      <div className="conversation" aria-live="polite">
        {turns.length === 0 && (
          <EmptyState title="Ask a question about your recorded activity">
            For example: {EXAMPLES.join(" · ")}
          </EmptyState>
        )}
        {turns.map((t) => (
          <article key={t.id} className="turn" aria-label={`Question: ${t.question}`}>
            <p className="turn-question">
              {t.question} <span className="muted">· {t.rangeLabel}</span>
            </p>
            {pending(t) && (
              <Waiting
                onStop={() => {
                  settle(t.id, { error: STOPPED_WAITING });
                }}
              >
                Searching your records and asking the local model…
              </Waiting>
            )}
            {t.error && (
              <p className="inline-notice" role="alert">
                {t.error}
              </p>
            )}
            {t.reply && (
              <GroundedReplyView
                reply={t.reply}
                onOpenReference={(r) => {
                  openReference(onOpenTimeline, r);
                }}
              />
            )}
          </article>
        ))}
      </div>

      <form
        className="ask-form"
        onSubmit={(e) => {
          void ask(e);
        }}
      >
        <textarea
          className="input ask-input"
          aria-label="Question"
          placeholder="What was I doing on Tuesday afternoon?"
          maxLength={MAX_QUESTION}
          rows={2}
          value={question}
          onChange={(e) => {
            setQuestion(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              e.currentTarget.form?.requestSubmit();
            }
          }}
        />
        <div className="ask-controls">
          <select
            className="input"
            aria-label="Time to search"
            value={rangeChoice}
            onChange={(e) => {
              setRangeChoice(e.target.value as "auto" | MemoryRangeId);
            }}
          >
            <option value="auto">Time from question (else 30 days)</option>
            {MEMORY_RANGES.map((r) => (
              <option key={r.id} value={r.id}>
                {r.label}
              </option>
            ))}
          </select>
          {turns.length > 0 && (
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => {
                setTurns([]);
              }}
            >
              Clear conversation
            </button>
          )}
          <button
            type="submit"
            className="button button-primary"
            disabled={busy || question.trim() === ""}
          >
            Ask
          </button>
        </div>
        <p className="muted ask-note">
          The conversation is not saved. Nothing is sent outside this computer.
        </p>
      </form>
    </section>
  );
}
