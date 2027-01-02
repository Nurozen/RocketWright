/**
 * The STEP files of other programs that parts can be made with: which the
 * project has and where each is used, and the way to bring one in
 * (`part_import_body`). A feature then names one by its id, in Boolean or
 * Transform, as it names another part.
 */
import { useRef, useState } from "react";
import type { FileFilter, schema } from "@rw/contracts";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { Units } from "../../state/types.ts";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { Modal } from "../../ui/Modal.tsx";
import { words } from "./featureForm.ts";
import { partIdFor } from "./model.ts";
import { lengthText } from "./partUnits.ts";

export const STEP_FILTERS: FileFilter[] = [{ name: "STEP", extensions: ["step", "stp"] }];

/** Asks for a STEP file; null when the person cancels. */
export type PickStep = () => Promise<string | null>;

const fileStem = (path: string): string => (path.split(/[/\\]/).at(-1) ?? path).replace(/\.(step|stp)$/i, "");

/** What a body is called before a part has it: the file's name is all there is. */
export const bodyName = (id: string): string => words(id);

/** What came in, in words: `2 solids, 30 × 20 × 10 mm`. */
export function broughtIn(out: schema.PartImportBodyOut, units: Units): string {
  const size = out.max_mm.map((v, k) => lengthText(v - out.min_mm[k]!, units).replace(/ \S+$/, ""));
  return `${out.body_count === 1 ? "1 solid" : `${out.body_count} solids`}, ${size.join(" × ")} ${units}`;
}

const fileSize = (bytes: number): string => (bytes < 1e6 ? `${Math.max(1, Math.round(bytes / 1e3))} kB` : `${(bytes / 1e6).toFixed(1)} MB`);

export function BodiesDialog({ store, pick, onClose }: { store: AppStore; pick: PickStep | null; onClose: () => void }) {
  const bodies = useAppState(store, (s) => s.parts.bodies);
  const list = useAppState(store, (s) => s.parts.list);
  const units = useAppState(store, (s) => s.ui.units);
  const [reading, setReading] = useState<string | null>(null);
  const [said, setSaid] = useState<{ tone: "success" | "danger"; text: string; notes: readonly string[] } | null>(null);
  /** A file whose name a body of the project has: one goes, or both stay. */
  const [clash, setClash] = useState<{ path: string; id: string } | null>(null);
  const close = useRef<HTMLButtonElement>(null);
  const partName = (id: string): string => list?.find((p) => p.id === id)?.name ?? id;

  const bring = async (path: string, id: string, replace = false): Promise<void> => {
    setClash(null);
    setSaid(null);
    setReading(fileStem(path));
    const out = await store.getState().parts.importBody(path, id, replace);
    setReading(null);
    if ("error" in out) setSaid({ tone: "danger", text: out.error, notes: [] });
    else setSaid({ tone: "success", text: `${bodyName(out.id)} is in the project: ${broughtIn(out, units)}.`, notes: out.notes ?? [] });
  };
  const choose = async (): Promise<void> => {
    const path = (await pick?.()) ?? null;
    if (path === null) return;
    // A part's id is not free for a body: a feature could not tell the two apart.
    const id = partIdFor(fileStem(path), (list ?? []).map((p) => p.id));
    if (bodies.some((b) => b.id === id)) {
      setSaid(null);
      setClash({ path, id });
    } else await bring(path, id);
  };
  const usedBy = clash === null ? [] : (bodies.find((b) => b.id === clash.id)?.used_by ?? []);

  return (
    <Modal
      open
      onClose={onClose}
      title="STEP bodies"
      testId="part-bodies"
      initialFocus={close}
      dismissOnEscape={reading === null}
      dismissOnOutside={reading === null}
      footer={
        <>
          <button ref={close} type="button" className="rw-button" disabled={reading !== null} onClick={onClose}>
            Close
          </button>
          <button type="button" className="rw-button rw-button--primary" data-testid="part-bodies.import" disabled={reading !== null || pick === null} aria-busy={reading !== null} title={pick === null ? "This window cannot choose files" : undefined} onClick={() => void choose()}>
            Import STEP file…
          </button>
        </>
      }
    >
      <p className="rw-part-bodies__what">A solid from another CAD program. Boolean joins one to a part or cuts it out, and Transform puts a copy of it in a part: both list it by its name.</p>
      {bodies.length === 0 ? (
        <p className="rw-part-bodies__none" data-testid="part-bodies.none">The project has none yet.</p>
      ) : (
        <ul className="rw-part-bodies" data-testid="part-bodies.list">
          {bodies.map((b) => (
            <li key={b.id} className="rw-part-bodies__row" data-testid="part-bodies.row" data-body={b.id}>
              <Icon name="sk-import" size={18} />
              <span className="rw-part-bodies__name" title={b.path}>{bodyName(b.id)}</span>
              <span className="rw-part-bodies__use">{(b.used_by ?? []).length === 0 ? "Not used yet" : `Used by ${b.used_by!.map(partName).join(", ")}`}</span>
              <span className="rw-part-bodies__size">{fileSize(b.bytes)}</span>
            </li>
          ))}
        </ul>
      )}
      {reading !== null && (
        <p className="rw-part-bodies__what" role="status">
          <Icon name="spinner" size={16} className="rw-spin" /> Reading {reading}…
        </p>
      )}
      {clash !== null && (
        <Banner tone="warning" testId="part-bodies.clash">
          The project has a {bodyName(clash.id)} already.{usedBy.length > 0 && ` Put in its place, this one changes ${usedBy.map(partName).join(", ")}.`}
          <span className="rw-part-bodies__ways">
            <button type="button" className="rw-button rw-button--small" data-testid="part-bodies.replace" onClick={() => void bring(clash.path, clash.id, true)}>
              Put it in its place
            </button>
            <button type="button" className="rw-button rw-button--small" data-testid="part-bodies.both" onClick={() => void bring(clash.path, partIdFor(clash.id, [...(list ?? []), ...bodies].map((x) => x.id)))}>
              Keep both
            </button>
          </span>
        </Banner>
      )}
      {said !== null && (
        <Banner tone={said.tone} testId="part-bodies.said">
          <DiagnosticText text={said.text} />
          {said.notes.map((n) => (
            <span key={n} className="rw-part-bodies__note">
              <DiagnosticText text={n.charAt(0).toUpperCase() + n.slice(1)} />
            </span>
          ))}
        </Banner>
      )}
    </Modal>
  );
}
