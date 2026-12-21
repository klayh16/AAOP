// TEMPORARY Milestone 2 UI. Not the designed interface: it exists only to launch, watch and
// stop real sessions until Milestone 3 replaces it with the screens from the design (TDS §13.0).
import { useCallback, useEffect, useState } from "react";
import {
  addProject,
  canStop,
  describeError,
  detectProviders,
  getSessionEvents,
  interruptSession,
  launchSession,
  listProjects,
  listProviders,
  listSessions,
  onAgentEvent,
  onSessionUpdated,
  type AgentEvent,
  type AgentSession,
  type Project,
  type ProviderInstallation,
} from "../lib/api";

function upsert(list: AgentSession[], session: AgentSession): AgentSession[] {
  const index = list.findIndex((s) => s.id === session.id);
  if (index === -1) return [session, ...list];
  const next = list.slice();
  next[index] = session;
  return next;
}

export default function M2Console() {
  const [providers, setProviders] = useState<ProviderInstallation[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState("");
  const [newPath, setNewPath] = useState("");
  const [prompt, setPrompt] = useState("");
  const [sessions, setSessions] = useState<AgentSession[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const run = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    const load = async () => {
      const [p, pr, s] = await Promise.all([listProviders(), listProjects(), listSessions()]);
      // Startup detection runs in the background; ask directly if it has not finished yet.
      setProviders(p.length > 0 ? p : await detectProviders());
      setProjects(pr);
      setSessions(s);
      const first = pr[0];
      if (first) setProjectId((current) => current || first.id);
    };
    load().catch((e: unknown) => setError(describeError(e)));
    const subscriptions = [
      onSessionUpdated((session) => {
        setSessions((list) => upsert(list, session));
      }),
    ];
    return () => {
      for (const s of subscriptions) void s.then((unlisten) => unlisten());
    };
  }, [run]);

  const current = sessions.find((s) => s.id === selected) ?? null;

  return (
    <section className="m2" aria-label="Milestone 2 console">
      <p className="m2-note">
        Temporary Milestone 2 console — replaced by the designed UI in Milestone 3.
      </p>
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}

      <h2>Provider</h2>
      {providers.length === 0 ? (
        <p>No Claude Code installation detected yet.</p>
      ) : (
        <ul>
          {providers.map((p) => (
            <li key={p.id}>
              <code>{p.executablePath}</code> — {p.version ?? "unknown version"} — {p.availability}
              {p.capabilities.problem ? ` (${p.capabilities.problem})` : ""}
            </li>
          ))}
        </ul>
      )}
      <button
        type="button"
        disabled={busy}
        onClick={() => void run(async () => setProviders(await detectProviders()))}
      >
        Detect Claude Code
      </button>

      <h2>Project</h2>
      <label>
        Project{" "}
        <select value={projectId} onChange={(e) => setProjectId(e.target.value)}>
          <option value="">Choose…</option>
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name} — {p.rootPath}
            </option>
          ))}
        </select>
      </label>
      <div className="m2-row">
        <input
          aria-label="Project folder"
          placeholder="/absolute/path/to/project"
          value={newPath}
          onChange={(e) => setNewPath(e.target.value)}
        />
        <button
          type="button"
          disabled={busy || !newPath.trim()}
          onClick={() =>
            void run(async () => {
              const project = await addProject(newPath.trim());
              setProjects(await listProjects());
              setProjectId(project.id);
              setNewPath("");
            })
          }
        >
          Add project
        </button>
      </div>

      <h2>Launch</h2>
      <textarea
        aria-label="Prompt"
        rows={3}
        placeholder="Prompt for Claude Code"
        value={prompt}
        onChange={(e) => setPrompt(e.target.value)}
      />
      <button
        type="button"
        disabled={busy || !projectId || !prompt.trim()}
        onClick={() =>
          void run(async () => {
            const session = await launchSession({ projectId, prompt });
            setSessions((list) => upsert(list, session));
            setSelected(session.id);
          })
        }
      >
        Launch
      </button>

      <h2>Sessions</h2>
      <ul className="m2-sessions">
        {sessions.map((s) => (
          <li key={s.id}>
            <button
              type="button"
              aria-pressed={s.id === selected}
              onClick={() => setSelected(s.id)}
            >
              <span data-status={s.status}>{s.status}</span> {s.id.slice(0, 8)} ·{" "}
              {s.modelName ?? "—"}
              {s.statusReason ? ` · ${s.statusReason}` : ""}
            </button>
          </li>
        ))}
      </ul>

      {current && (
        <>
          <h2>
            Session {current.id.slice(0, 8)} — {current.status}
          </h2>
          {canStop(current) && (
            <button
              type="button"
              disabled={busy}
              onClick={() => void run(async () => void (await interruptSession(current.id)))}
            >
              Stop
            </button>
          )}
          <SessionEvents key={current.id} sessionId={current.id} />
        </>
      )}
    </section>
  );
}

/** Stored events plus live ones for one session. Keyed by session id, so it starts empty. */
function SessionEvents({ sessionId }: { sessionId: string }) {
  const [events, setEvents] = useState<AgentEvent[]>([]);

  useEffect(() => {
    let active = true;
    const merge = (incoming: AgentEvent[]) => {
      setEvents((list) => {
        const ids = new Set(list.map((e) => e.id));
        const merged = [...list, ...incoming.filter((e) => !ids.has(e.id))];
        return merged.sort((a, b) => (a.sequenceNo ?? 0) - (b.sequenceNo ?? 0));
      });
    };
    const unlisten = onAgentEvent((event) => {
      if (event.sessionId === sessionId) merge([event]);
    });
    void getSessionEvents(sessionId).then((loaded) => {
      if (active) merge(loaded);
    });
    return () => {
      active = false;
      void unlisten.then((f) => f());
    };
  }, [sessionId]);

  return (
    <ol className="m2-events" aria-label="Events">
      {events.map((e) => (
        <li key={e.id}>
          <code>
            #{e.sequenceNo} {e.source} {e.eventType}
          </code>{" "}
          {e.summary}
        </li>
      ))}
    </ol>
  );
}
