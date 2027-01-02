// Starting the benchmark. Its report opens when it is scored.
import type { App } from "../../app.ts";
import { say } from "../../state/i18n.ts";
import { showHistory } from "./history.ts";
import { showReport } from "./report.ts";

export async function startBenchmark(app: App): Promise<void> {
  const before = app.facts.known.benchmark;
  if (!(await app.job("tune.benchmark"))) return;
  // Only of this run: one that the player chose not to start leaves the last one's.
  const scored = app.facts.known.benchmark;
  if (scored && scored !== before) await showReport(app, scored.id, showHistory, scored.notes.map(say));
}
