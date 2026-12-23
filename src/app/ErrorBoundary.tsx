import { Component, type ErrorInfo, type ReactNode } from "react";
import { RotateCcw, Send } from "lucide-react";
import { call } from "../lib/api";
import { t } from "../lib/i18n";

/** Sends an error from the window to the app's in-memory log; never throws. */
export function logClientError(kind: string, error: unknown, stack?: string) {
  const message = error instanceof Error ? error.message : String(error);
  const trace = stack ?? (error instanceof Error ? error.stack : undefined);
  void call("log_client_error", { kind, message, stack: trace ?? null }).catch(() => {});
}

let installed = false;
/** Errors outside React (event handlers, promises nobody awaited) go to the log too. */
export function installErrorLogging(target: Window = window) {
  if (installed) return;
  installed = true;
  target.addEventListener("error", (e) => logClientError("error", e.error ?? e.message));
  target.addEventListener("unhandledrejection", (e) => logClientError("unhandledrejection", e.reason));
}

type State = { failed: boolean; sent?: boolean };

/**
 * If a screen fails to draw, show a way back instead of an empty window: the
 * error is logged, and "Try again" redraws (a reload is the second resort).
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    logClientError("render", error, `${error.stack ?? ""}\n${info.componentStack ?? ""}`);
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <main className="app-crash" role="alert">
        <h1>{t("Something went wrong on this screen")}</h1>
        <p>{t("Your library and downloads are safe. Try again, or reload the app.")}</p>
        <div className="app-crash-actions">
          <button type="button" className="button primary" onClick={() => this.setState({ failed: false })}>
            <RotateCcw size={15} /> {t("Try again")}
          </button>
          <button type="button" className="button secondary" onClick={() => window.location.reload()}>
            {t("Reload app")}
          </button>
          <button type="button" className="button secondary" onClick={() => void call("send_problem_report", { note: "Screen error" }).then(() => this.setState({ sent: true })).catch(() => {})}>
            <Send size={15} /> {t(this.state.sent ? "Report sent" : "Send problem report")}
          </button>
        </div>
      </main>
    );
  }
}
