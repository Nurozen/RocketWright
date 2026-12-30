/**
 * The open part in 3D: the bodies as the CAD worker built them, the view cube
 * and the section plane, with what can be pointed at laid over them
 * (`PartPicking`). While a change is being built the last shape stays, dimmed.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import { SectionBar } from "../../viewport/SectionBar.tsx";
import { buildTopoIndex, flatNormal } from "../../viewport/topoPick.ts";
import { cameraBasis } from "../../viewport/views.ts";
import { overlayOpen } from "../assembly/partOps.ts";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { PreviewView, type PreviewBackend, type PreviewLook } from "../fabricate/previewView.ts";
import { bodiesOf, bodyCount, stateNote, unbuilt, type PartDoc, type PartEntry } from "./model.ts";
import { buildPartScene, sectionAt, sectionRange, type PartBodyMesh, type PartScene } from "./partScene.ts";
import { MeasurePanel } from "./MeasurePanel.tsx";
import { pageKey, PartPicking, type PickModel } from "./PartPicking.tsx";
import { registerPartsProbe } from "./partsProbe.ts";
import { facePose, usePartsUi, type PartsUi, type SectionAxis } from "./partsUi.ts";
import { topoWords } from "./topoWords.ts";
import { meshKeys, usePartMeshes } from "./usePartMeshes.ts";
import { ViewCube, type CubeBasis } from "./ViewCube.tsx";

const FIT = { x0: 0.07, y0: 0.12, x1: 0.9, y1: 0.86 };
const AXES: readonly SectionAxis[] = ["x", "y", "z"];

const lookOf = (ui: PartsUi): PreviewLook => ({ view: "iso", bed: false, shadows: true, section: ui.get().section.on, dimensions: false, pose: ui.get().pose });

export type PartViewState = "loading" | "building" | "ready" | "empty" | "error" | "disabled";

export interface PartViewProps {
  store: AppStore;
  httpBase: string;
  projectId: string;
  entry: PartEntry;
  doc: PartDoc | null;
  docError: string | null;
  ui: PartsUi;
  meshDeps: KernelMeshDeps;
}

/** The step a slider moves by: a round number near a two-hundredth of the range. */
export function sliderStep(span: number): number {
  if (!(span > 0)) return 0.1;
  return Math.min(1, Math.max(0.01, 10 ** Math.floor(Math.log10(span / 100))));
}

export function PartView({ store, httpBase, projectId, entry, doc, docError, ui, meshDeps }: PartViewProps) {
  const { section, pose, measure } = usePartsUi(ui);
  const makers = useAppState(store, (s) => s.parts.makers);
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewRef = useRef<PreviewView | null>(null);
  const sceneRef = useRef<{ part: string; scene: PartScene } | null>(null);
  const [shape, setShape] = useState<{ part: string; scene: PartScene; bodies: PartBodyMesh[] } | null>(null);
  const [backend, setBackend] = useState<PreviewBackend>("pending");
  const [basis, setBasis] = useState<CubeBasis>(() => cameraBasis(pose));
  /** What is on the canvas, once it has been drawn. */
  const [drawn, setDrawn] = useState<{ part: string; keys: string; box: PartScene["box"] } | null>(null);
  const meshes = usePartMeshes(httpBase, projectId, doc, meshDeps);

  useEffect(() => {
    const canvas = canvasRef.current;
    const host = hostRef.current;
    if (canvas === null || host === null) return;
    const view = new PreviewView(canvas, FIT);
    viewRef.current = view;
    const ro = new ResizeObserver(() => view.resize(host.clientWidth, host.clientHeight));
    ro.observe(host);
    view.resize(host.clientWidth, host.clientHeight);
    const off = view.onFrame(() => setBasis(view.basis()));
    void view.init().then((b) => {
      if (viewRef.current === view) setBackend(b);
    });
    return () => {
      off();
      ro.disconnect();
      view.dispose();
      viewRef.current = null;
      sceneRef.current = null;
    };
  }, []);

  const bodies = meshes.phase === "ready" ? meshes : null;
  useEffect(() => {
    const view = viewRef.current;
    if (view === null || backend === "pending" || backend === "none") return;
    if (bodies === null) {
      // A part with nothing in it, or another part on its way, must not show the last one's shape.
      if (sceneRef.current !== null && (meshes.phase === "none" || sceneRef.current.part !== entry.id) && !unbuilt(entry.state)) {
        view.setScene(null, "print");
        sceneRef.current = null;
        setShape(null);
        setDrawn(null);
      }
      return;
    }
    const scene = buildPartScene(bodies.bodies);
    const same = sceneRef.current?.part === bodies.part;
    sceneRef.current = { part: bodies.part, scene };
    setShape({ part: bodies.part, scene, bodies: bodies.bodies });
    scene.cut(ui.get().section);
    view.setLook(lookOf(ui));
    view.setScene(scene, "print", same);
    let live = true;
    const off = view.onFrame(() => {
      off();
      requestAnimationFrame(() => requestAnimationFrame(() => live && setDrawn({ part: bodies.part, keys: bodies.keys, box: scene.box })));
    });
    return () => {
      live = false;
      off();
    };
    // `ui` is read here once; later changes go through the effects below.
  }, [bodies, backend, meshes.phase, entry.id, entry.state]);

  useEffect(() => {
    viewRef.current?.setLook(lookOf(ui));
    // With no renderer the cube still turns to the view asked for.
    if (backend === "none") setBasis(cameraBasis(pose));
  }, [ui, pose, section.on, backend]);

  useEffect(() => {
    sceneRef.current?.scene.cut(section);
    viewRef.current?.invalidate();
  }, [section]);

  const index = useMemo(() => (shape === null ? null : buildTopoIndex(shape.bodies)), [shape]);
  const features = doc?.features;
  const model = useMemo((): PickModel | null => {
    if (shape === null || index === null || shape.part !== entry.id) return null;
    const list = features ?? [];
    // A body is named for the feature that began it, `f6`, or `f6.2` for a piece of it.
    const bodyName = (body: string): string => {
      const [id, piece] = body.split(".");
      const name = list.find((f) => f.id === id)?.name ?? "Body";
      return piece === undefined ? name : `${name}, body ${piece}`;
    };
    return { part: shape.part, scene: shape.scene, bodies: shape.bodies, index, words: topoWords(shape.bodies, { features: list, bodyName, makers: makers?.part === shape.part ? makers.of : undefined }) };
  }, [shape, index, entry.id, features, makers]);

  const fit = useCallback(() => {
    viewRef.current?.fitView();
  }, []);
  const latest = useRef(model);
  latest.current = model;
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || !pageKey(e) || overlayOpen(document)) return;
      if (e.code === "KeyF") fit();
      else if (e.code === "KeyM") ui.setMeasure(!ui.get().measure);
      else if (e.code === "KeyB") ui.setBox(!ui.get().box);
      else if (e.code === "KeyN") {
        const face = store.getState().parts.picks.findLast((p) => p.kind === "face") ?? ui.hover.get()?.stack.find((h) => h.topo.kind === "face")?.topo;
        const mesh = latest.current?.bodies.find((b) => b.body === face?.body)?.mesh;
        const n = face === undefined || mesh === undefined ? null : flatNormal(mesh, face.index);
        if (n === null) return;
        ui.aim(facePose([n.x, n.y, n.z]));
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [store, ui, fit]);

  useEffect(() => registerPartsProbe(() => (viewRef.current === null || latest.current === null ? null : { model: latest.current, camera: viewRef.current.pickCamera() })), []);

  const onScreen = drawn !== null && drawn.part === entry.id;
  const note = stateNote(entry);
  const building = unbuilt(entry.state);
  const shapeless = doc !== null && !building && entry.state === "current" && (bodiesOf(doc) ?? 0) === 0;
  const error = docError ?? (meshes.phase === "error" ? meshes.message : null);
  const elsewhere = doc !== null && entry.state === "current" && !shapeless && meshKeys(doc) === "";
  const state: PartViewState =
    backend === "none"
      ? "disabled"
      : building
        ? "building"
        : error !== null || note?.tone === "danger"
          ? "error"
          : shapeless
            ? "empty"
            : elsewhere
              ? "error"
              : onScreen && drawn.keys === meshKeys(doc)
                ? "ready"
                : "loading";
  const count = doc === null ? null : bodiesOf(doc);
  const range = drawn === null ? null : sectionRange(drawn.box, section.axis);
  const at = drawn === null ? 0 : sectionAt(drawn.box, section);
  const step = range === null ? 1 : sliderStep(range.max - range.min);

  return (
    <div className="rw-part-view" data-testid="parts.view" data-state={state} data-part={entry.id} data-backend={backend} data-section={section.on ? section.axis : "off"} data-section-at={section.on && drawn !== null ? at.toFixed(3) : undefined} aria-busy={state === "loading" || state === "building"}>
      <div className="rw-part-view__stage" ref={hostRef} data-stale={onScreen && (state === "building" || state === "loading") ? "true" : undefined}>
        <canvas ref={canvasRef} className="rw-part-view__canvas" tabIndex={0} role="application" aria-roledescription="3D view" aria-label={`${entry.name}${count === null ? "" : `, ${bodyCount(count)}`}. Arrow keys step through its faces and edges, Enter picks.`} />
        <PartPicking store={store} ui={ui} entry={entry} doc={doc} model={backend === "none" ? null : model} view={viewRef} host={hostRef} frame={basis} actions={{ fit }} />
      </div>
      <p className="rw-part-view__name" data-testid="parts.view.name">
        <Icon name="part" size={18} />
        <span className="rw-part-view__title">{entry.name}</span>
        {count !== null && !building && <span className="rw-part-view__bodies">· {bodyCount(count)}</span>}
      </p>
      <ViewCube basis={basis} onView={ui.look} />
      <div className="rw-part-view__foot">
        {(state === "building" || state === "loading") && (
          <p className="rw-part-view__note" role="status">
            <Icon name="spinner" size={18} className="rw-spin" />
            {state === "building" ? "Building the part…" : "Loading the part…"}
          </p>
        )}
        {note !== null && (
          <p className="rw-part-view__note" data-tone={note.tone} data-testid="parts.view.note" role="status">
            <Icon name={note.tone === "info" ? "info" : "alert"} size={18} />
            <span><DiagnosticText text={note.text} /></span>
          </p>
        )}
        {error !== null && note?.tone !== "danger" && (
          <p className="rw-part-view__note" data-tone="danger" data-testid="parts.view.error" role="status">
            <Icon name="alert" size={18} />
            <span><DiagnosticText text={error} /></span>
          </p>
        )}
        {elsewhere && error === null && (
          <p className="rw-part-view__note" data-testid="parts.view.elsewhere" role="status">
            <Icon name="info" size={18} />
            This part was built on another computer, so its numbers are known here and its shape is not.
          </p>
        )}
        {state === "disabled" && (
          <p className="rw-part-view__note" role="status">
            The 3D view needs WebGPU or WebGL here.
          </p>
        )}
        {(doc?.warnings ?? []).map((w) => (
          <p key={w} className="rw-part-view__note" data-tone="warning" data-testid="parts.view.warning">
            <Icon name="alert" size={18} />
            {w.charAt(0).toUpperCase() + w.slice(1)}
          </p>
        ))}
      </div>
      {state === "empty" && (
        <div className="rw-parts-empty" data-testid="parts.view.empty">
          <p className="rw-parts-empty__title">This part has no shape yet</p>
          <p className="rw-parts-empty__hint">Ask the agent to draw it: say what it holds, its sizes, and where it sits in the rocket.</p>
        </div>
      )}
      {measure && <MeasurePanel store={store} ui={ui} entry={entry} model={model} />}
      {section.on && range !== null && (
        <SectionBar
          value={at}
          min={range.min}
          max={range.max}
          step={step}
          text={`${at.toFixed(step < 0.1 ? 2 : 1)} mm`}
          onChange={(v) => ui.setSection({ at: v })}
          onCentre={() => ui.setSection({ at: null })}
        >
          <div className="rw-section-bar__axes" role="radiogroup" aria-label="Plane across">
            {AXES.map((a) => (
              <button key={a} type="button" role="radio" className="rw-section-bar__button" data-testid={`section-bar.axis-${a}`} aria-checked={section.axis === a} title={`Cut across ${a.toUpperCase()}`} onClick={() => ui.setSection({ axis: a })}>
                {a.toUpperCase()}
              </button>
            ))}
          </div>
          <button type="button" className="rw-section-bar__button" data-testid="section-bar.flip" aria-pressed={section.flip} title="Cut away the other half" onClick={() => ui.setSection({ flip: !section.flip })}>
            Flip
          </button>
        </SectionBar>
      )}
    </div>
  );
}
