import { useEffect, useState } from "react";
import { describeError, getRuntimeStatus, type RuntimeStatus } from "./lib/api";
import M2Console from "./dev/M2Console";
import "./App.css";

type LoadState =
  | { kind: "loading" }
  | { kind: "error"; message: string }
  | { kind: "ready"; status: RuntimeStatus };

export default function App() {
  const [state, setState] = useState<LoadState>({ kind: "loading" });

  useEffect(() => {
    let active = true;
    getRuntimeStatus()
      .then((status) => {
        if (active) setState({ kind: "ready", status });
      })
      .catch((error: unknown) => {
        if (active) setState({ kind: "error", message: describeError(error) });
      });
    return () => {
      active = false;
    };
  }, []);

  return (
    <main className="shell">
      <h1>AAOP</h1>
      <p className="subtitle">Autonomous Agent Operations Platform</p>
      {state.kind === "loading" && <p role="status">Connecting to runtime…</p>}
      {state.kind === "error" && (
        <p role="alert" className="error">
          Runtime unavailable: {state.message}
        </p>
      )}
      {state.kind === "ready" && (
        <dl className="status">
          <dt>Runtime</dt>
          <dd>v{state.status.appVersion}</dd>
          <dt>Milestone</dt>
          <dd>{state.status.milestone}</dd>
          <dt>Database schema</dt>
          <dd>{state.status.databaseSchemaVersion}</dd>
        </dl>
      )}
      {state.kind === "ready" && <M2Console />}
    </main>
  );
}
