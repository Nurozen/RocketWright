/**
 * One export warning as a banner (mockup 08): the lead in the warning colour,
 * then what the file will hold and what to do, from `warningCopy`. Files
 * view, the result view and quick export all draw it, so a warning reads
 * the same in each. `data-code` carries the engine's code for the bar
 * tooling; the engine's own text stays on the banner's `title`.
 */
import { Icon } from "../../shell/Icon.tsx";
import { diagnosticPlainText } from "../../ui/DiagnosticText.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { partNames } from "./customPart.ts";
import { componentIndex, warningsOf, type ExportOut } from "./model.ts";
import { warningCopy, type ExportDiagnostic, type WarningNames } from "./warningCopy.ts";
import "../../ui/ui.css";
import "./exportWarning.css";

export function ExportWarning({ d, names, testId, className }: { d: ExportDiagnostic; names: WarningNames; testId: string; className?: string }) {
  const c = warningCopy(d, names);
  const engine = [d.message, d.hint].filter((s): s is string => s != null && s !== "").map(diagnosticPlainText).join(" — ");
  return (
    <div className={["rw-ui-banner", "rw-export-warning", className].filter(Boolean).join(" ")} role="status" data-tone="warning" data-testid={testId} data-code={d.code} data-copy={c.fallback ? "engine" : "app"} title={engine}>
      <span className="rw-ui-banner__icon">
        <Icon name="alert" size={20} />
      </span>
      <span className="rw-ui-banner__text">
        <strong className="rw-export-warning__lead" data-testid={`${testId}.lead`}>
          {c.lead}
        </strong>
        {c.detail !== null && <> {c.detail}</>}
        {c.remedy !== null && <> {c.remedy}</>}
      </span>
    </div>
  );
}

/** Every warning of an export answer, as banners. */
export function ExportWarnings({ store, out, testId, className }: { store: AppStore; out: ExportOut | null; testId: string; className?: string }) {
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const list = useAppState(store, (s) => s.parts.list);
  const names: WarningNames = { index: componentIndex(evaluated), out, parts: partNames(list, evaluated) };
  return (
    <>
      {warningsOf(out).map((d, i) => (
        <ExportWarning key={`${d.code}-${i}`} d={d} names={names} testId={testId} {...(className === undefined ? {} : { className })} />
      ))}
    </>
  );
}
