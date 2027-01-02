/**
 * The open placement of a custom part: what it is now, what the person has
 * made of it, and the draft that shows it. Nothing is written until the tick,
 * which is one step of the design history whatever was tried before it.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { componentRef, placementFault, useAppState, type AppStore, type Placing } from "../../state/index.ts";
import type { ComponentFaces, FaceSet } from "../../viewport/componentFaces.ts";
import type { MateTarget } from "../../viewport/mates.ts";
import type { SourceFilesLike } from "../components/source.ts";
import { componentIdFor, documentWords, firstPlacement, followers, newPartOps, placementOps, readPlacement, type Component, type Placement } from "./placement.ts";
import { flightNumbers } from "./placementCheck.ts";
import { overlayOpen } from "./partOps.ts";
import { useFaces, type Faces } from "./useFaces.ts";
import { selectedComponentIds } from "../../state/slices/selection.ts";

/** How long a placement has to stand still before its shapes are compared (ms): that takes the CAD worker seconds, and a field that is stepped through changes many times. */
export const REST_MS = 600;

export interface OpenPlacement {
  /** The component; for one that is not in the rocket yet, the id it will have. */
  id: string;
  document: string;
  name: string;
  isNew: boolean;
  value: Placement;
  /** It differs from what is written, and the draft shows it. */
  edited: boolean;
  /** Picking is on: the next click in the view says what the part goes on. */
  armed: boolean;
  arm(on: boolean): void;
  skip: ReadonlySet<string>;
  components: readonly Component[];
  files: SourceFilesLike;
  /** The faces of what it is on, once they are known. */
  faces: FaceSet | null;
  /** What is known of the faces of everything. */
  allFaces: Faces;
  /** Only a new part's: one that is in the rocket has its own on the Components page. */
  material: string | null;
  setMaterial(material: string | null): void;
  change(part: Partial<Placement>): void;
  /** Puts it on something else, with nothing between them. */
  placeOn(on: MateTarget): void;
  /** Tries the same placement on the rocket as it now is. */
  again(): void;
  commit(): Promise<void>;
  cancel(): void;
  /** The tick was pressed: until the answer, nothing of it can be changed or given up. */
  saving: boolean;
}

const NO_FILES: SourceFilesLike = {};
const NO_COMPONENTS: readonly Component[] = [];

/** What parts here are mostly made of: a printed part without a material has no mass. */
function usualMaterial(components: readonly Component[], document: string): string | null {
  const parts = components.filter((c) => c.shape.type === "part" && c.material != null);
  return (parts.find((c) => c.shape.type === "part" && c.shape.document === document) ?? parts[0])?.material ?? null;
}

export function usePlacement(store: AppStore, source: ComponentFaces | null = null): OpenPlacement | null {
  const placing = useAppState(store, (s) => s.ui.placing);
  const components = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? NO_COMPONENTS);
  const files = useAppState(store, (s) => s.project.snapshot?.files.files ?? NO_FILES) as SourceFilesLike;
  const modelHash = useAppState(store, (s) => s.project.snapshot?.evaluated?.model_hash ?? null);
  const drafting = useAppState(store, (s) => s.draft.ops.length > 0);
  const [mine, setMine] = useState<{ of: Placing; value: Placement; material: string | null } | null>(null);
  const [armed, setArmed] = useState(false);
  const [saving, setSaving] = useState(false);

  const start = useMemo(() => {
    if (placing === null) return null;
    if ("id" in placing) {
      const c = components.find((o) => o.id === placing.id);
      const value = c === undefined ? null : readPlacement(files, c, components);
      return c === undefined || value === null || c.shape.type !== "part" ? null : { id: c.id, document: c.shape.document, name: c.name, isNew: false, value, component: c };
    }
    const value = firstPlacement(components, []);
    return value === null ? null : { id: componentIdFor(components, placing.document), document: placing.document, name: documentWords(files, placing.document).name, isNew: true, value, component: null };
  }, [placing, components, files]);

  const own = mine !== null && mine.of === placing ? mine : null;
  const settling = useRef(false);

  const show = useCallback(
    async (value: Placement, material: string | null): Promise<void> => {
      if (placing === null || start === null || settling.current) return;
      setMine({ of: placing, value, material });
      const draft = () => store.getState().draft;
      // An edit of another kind that is still open is the person's own work: it is kept, as its own step.
      if (draft().ops.length > 0 && draft().placement === null) await draft().commit();
      draft().discard();
      const ops = start.component === null ? newPartOps(components, start.id, start.document, material, value) : placementOps(files, components, start.component, value);
      if (ops.length > 0) await draft().edit(ops, `Place ${start.name}`, { of: placing, id: start.id });
    },
    [store, placing, start, components, files],
  );
  const fail = useCallback((e: unknown) => store.getState().ui.setPartDialog({ kind: "error", title: "The part could not be placed there", message: e instanceof Error ? e.message : String(e) }), [store]);

  // A part that is not in the rocket shows where it would go at once, and waits for a click that says where it should.
  const begun = useRef<Placing | null>(null);
  useEffect(() => {
    if (placing === begun.current) return;
    begun.current = placing;
    setArmed(placing !== null && "document" in placing);
    if (placing === null || !("document" in placing)) return;
    if (start === null) return fail(new Error("Nothing in the rocket can hold a part yet. Add a tube first."));
    const value = firstPlacement(components, selectedComponentIds(store.getState().selection.refs)) ?? start.value;
    store.getState().selection.select([componentRef(start.id)], "tree");
    void show(value, usualMaterial(components, placing.document)).catch(fail);
  }, [placing, start, components, show, store, fail]);

  // The part is gone (undone, or deleted by the agent), or there is nothing to put it in.
  const lost = placing !== null && start === null && components.length > 0;
  useEffect(() => {
    if (!lost) return;
    if (store.getState().draft.placement !== null) store.getState().draft.discard();
    store.getState().ui.setPlacing(null);
  }, [lost, store]);

  // Undo takes an open draft away: the panel goes back with it.
  const had = useRef(false);
  useEffect(() => {
    if (had.current && !drafting && !settling.current && placing !== null && own !== null) {
      setMine(null);
      if ("document" in placing) store.getState().ui.setPlacing(null);
    }
    had.current = drafting;
  }, [drafting, placing, own, store]);

  const close = useCallback((): void => {
    setMine(null);
    setArmed(false);
    // Another part's may have been opened since.
    if (store.getState().ui.placing === placing) store.getState().ui.setPlacing(null);
  }, [store, placing]);

  const cancel = useCallback((): void => {
    if (settling.current) return;
    const { draft, selection } = store.getState();
    if (draft.placement?.of === placing) draft.discard();
    if (start?.isNew === true) selection.select([], "tree");
    close();
  }, [store, placing, start, close]);

  const commit = useCallback(async (): Promise<void> => {
    const { draft, project } = store.getState();
    if (settling.current) return;
    if (draft.ops.length === 0) return close();
    const check = project.snapshot?.check ?? null;
    settling.current = true;
    setSaving(true);
    try {
      const out = await draft.commit();
      if (check !== null) store.getState().ui.setPlaced({ modelHash: out.model_hash, before: flightNumbers(check) });
      close();
    } catch {
      // `draft.error` has it, and the panel shows that.
    } finally {
      settling.current = false;
      setSaving(false);
    }
  }, [store, close]);

  // Escape stops the picking first, then gives the placement up. What is open over the page has it before the panel.
  const open = start !== null;
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent): void => {
      if (e.key !== "Escape" || e.defaultPrevented || overlayOpen(document)) return;
      e.preventDefault();
      if (armed) setArmed(false);
      else cancel();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, armed, cancel]);

  // What is at rest is compared with what is round it, before the tick.
  const draft = useAppState(store, (s) => s.draft);
  const ready = start !== null && draft.placement?.of === placing && draft.ops.length > 0 && !draft.pending && !draft.stale && draft.error === null && draft.previewError === null && placementFault(draft) === null;
  const ops = draft.ops;
  useEffect(() => {
    if (!ready) return;
    const t = setTimeout(() => void store.getState().draft.compareSolids(), REST_MS);
    return () => clearTimeout(t);
  }, [ready, ops, store]);

  const skip = useMemo(() => (start === null ? new Set<string>() : followers(components, start.id)), [components, start]);
  const on = own?.value.on.component ?? start?.value.on.component ?? null;
  const engineUp = useAppState(store, (s) => s.project.snapshot?.sidecar?.state === "ready");
  const allFaces = useFaces(source, modelHash, components, on, armed, skip, engineUp);
  const known = allFaces.known;
  useEffect(() => store.getState().draft.lendFaces([...known.values()].flatMap((f) => f.measured)), [known, store]);
  if (start === null) return null;
  const value = own?.value ?? start.value;
  const material = own?.material ?? null;
  const change = (part: Partial<Placement>): void => void show({ ...value, ...part }, material).catch(fail);
  return {
    id: start.id,
    document: start.document,
    name: start.name,
    isNew: start.isNew,
    value,
    edited: own !== null && drafting,
    armed,
    arm: setArmed,
    skip,
    components,
    files,
    faces: allFaces.known.get(value.on.component) ?? null,
    allFaces,
    material,
    setMaterial: (m) => void show(value, m).catch(fail),
    change,
    placeOn(on) {
      setArmed(false);
      void show({ ...value, on, x: "", y: "", z: "", turn: "", flip: false }, material).catch(fail);
    },
    again: () => void show(value, material).catch(fail),
    commit,
    cancel,
    saving,
  };
}
