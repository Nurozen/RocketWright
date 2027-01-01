/**
 * The line under the Assembly view of a rocket with custom parts: whether
 * anything interferes, and the mass, the centre of gravity and the stability,
 * each with what the open placement, or the one just made, did to it.
 */
import { useMemo } from "react";
import { placementFault, useAppState, type AppStore } from "../../state/index.ts";
import { diagnosticPlainText } from "../../ui/DiagnosticText.tsx";
import type { Component } from "./placement.ts";
import { draftedCheck, flightNow, flightRows, rocketVerdict } from "./placementCheck.ts";
import { VerdictIcon } from "./PlacementPanel.tsx";
import "./placement.css";

export function AssemblyStatus({ store, components }: { store: AppStore; components: readonly Component[] }) {
  const units = useAppState(store, (s) => s.ui.units);
  const check = useAppState(store, (s) => s.project.snapshot?.check ?? null);
  const draft = useAppState(store, (s) => s.draft);
  const placed = useAppState(store, (s) => s.ui.placed);
  const edited = draft.ops.length > 0;
  const fault = draft.error ?? draft.previewError ?? placementFault(draft);
  const verdict = useMemo(() => rocketVerdict(components, edited ? draftedCheck(check, draft.solids, fault) : check, units), [components, check, units, edited, draft.solids, fault]);
  const flight = flightNow(check, draft, placed);
  const waiting = edited && draft.pending && draft.previewCheck === null && draft.delta === null;
  // A part that is not built has no mass in these numbers, and they must not pass for the whole rocket's.
  // The session's answer to a draft has them built, where it could.
  const waits = edited && draft.delta === null && draft.previewCheck === null;
  const unbuilt = (waits ? (draft.preview?.components ?? components) : components).filter((c) => c.shape.type === "part" && (c.shape.status !== "current" || (edited && draft.delta?.new_diagnostics.some((d) => d.code === "RW-W151" && d.path?.startsWith(`/c/${c.id}/`)) === true)));
  return (
    <div className="rw-asm-status" role="status" aria-label="What the design check says" data-testid="assembly.status" data-edited={edited ? "true" : undefined}>
      <span className="rw-asm-status__item rw-asm-status__verdict" data-testid="assembly.interference" data-tone={verdict.tone} title={verdict.detail === undefined ? undefined : diagnosticPlainText(verdict.detail)}>
        <VerdictIcon verdict={verdict} size={18} />
        <span className="rw-asm-status__words">{verdict.text}</span>
      </span>
      {flight !== null &&
        flightRows(flight, units).map((r) => (
          <span key={r.key} className="rw-asm-status__item" data-testid={`assembly.${r.key}`} data-pending={waiting ? "true" : undefined}>
            <span className="rw-asm-status__label">{r.label}</span> <span className="rw-asm-status__value">{r.value}</span>
            {r.change !== undefined && <span className="rw-asm-status__change"> {r.change}</span>}
          </span>
        ))}
      {unbuilt.length > 0 && (
        <span className="rw-asm-status__item rw-asm-status__missing" data-testid="assembly.unbuilt" title={`Not built yet, so without mass here: ${unbuilt.map((c) => c.name).join(", ")}.`}>
          <VerdictIcon verdict={{ tone: "warn", text: "" }} />
          {unbuilt.length === 1 ? `Without ${unbuilt[0]!.name}` : `Without ${unbuilt.length} parts`}
        </span>
      )}
    </div>
  );
}
