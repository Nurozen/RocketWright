/**
 * The open part in 3D: the bodies as the CAD worker built them, the view cube
 * and the section plane, with what can be pointed at laid over them
 * (`PartPicking`). While a change is being built the last shape stays, dimmed.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three/webgpu";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import { SectionBar } from "../../viewport/SectionBar.tsx";
import type { TopoKind } from "../../viewport/topo.ts";
import { buildTopoIndex, edgeAt, flatNormal, topoOf } from "../../viewport/topoPick.ts";
import { cameraBasis } from "../../viewport/views.ts";
import { overlayOpen } from "../assembly/partOps.ts";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { PreviewView, type PreviewBackend, type PreviewLook } from "../fabricate/previewView.ts";
import { useAgentWork, usePickedUp } from "./AgentSteps.tsx";
import { agentWriting, type PickedUp } from "./coedit.ts";
import { bodiesOf, bodyCount, stateNote, unbuilt, type PartDoc, type PartEntry } from "./model.ts";
import { buildPartScene, looksOf, sectionAt, sectionRange, type PartBodyMesh, type PartScene } from "./partScene.ts";
import { DragHandle } from "./DragHandle.tsx";
import { featureHandle, type FeatureHandle } from "./featureHandle.ts";
import { MeasurePanel } from "./MeasurePanel.tsx";
import { pageKey, PartPicking, type PickModel } from "./PartPicking.tsx";
import { registerPartsProbe } from "./partsProbe.ts";
import { facePose, usePartsUi, type PartsUi, type SectionAxis } from "./partsUi.ts";
import { topoWords } from "./topoWords.ts";
import { meshKeys, usePartMeshes, type MeshCache, type Meshed } from "./usePartMeshes.ts";
import { ViewCube, type CubeBasis } from "./ViewCube.tsx";

const FIT = { x0: 0.07, y0: 0.12, x1: 0.9, y1: 0.86 };
const KINDS: readonly TopoKind[] = ["face", "edge", "vertex", "body"];
const NOTHING: readonly PartBodyMesh[] = [];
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

/** What to mark of a person's change: the feature, and for one that is only drawn or placed (a sketch, a plane) what is made straight from it. */
export function markOf({ features }: PickedUp, doc: PartDoc): { name: string; ids: readonly string[] } | null {
  const there = features.filter((f) => doc.features.some((x) => x.id === f.id));
  if (there.length === 0) return null;
  const from = doc.features.filter((f) => {
    const fields = JSON.stringify(f.fields ?? {});
    return there.some(({ id }) => fields.includes(`"${id}"`) || fields.includes(`"${id}/`));
  });
  return { name: there[0]!.name, ids: [...there, ...from].map((f) => f.id) };
}

/** The step a slider moves by: a round number near a two-hundredth of the range. */
export function sliderStep(span: number): number {
  if (!(span > 0)) return 0.1;
  return Math.min(1, Math.max(0.01, 10 ** Math.floor(Math.log10(span / 100))));
}

export function PartView({ store, httpBase, projectId, entry, doc, docError, ui, meshDeps }: PartViewProps) {
  const { section, pose, measure, why } = usePartsUi(ui);
  const dialog = useAppState(store, (s) => s.parts.dialog);
  const bar = useAppState(store, (s) => s.parts.bar);
  const rolled = useAppState(store, (s) => s.parts.rolled);
  const units = useAppState(store, (s) => s.ui.units);
  const makers = useAppState(store, (s) => s.parts.makers);
  const writing = useAppState(store, (s) => agentWriting(s.project.snapshot?.writing, entry.id));
  const { steps } = useAgentWork(store, doc);
  const picked = usePickedUp(store, doc?.part ?? null);
  const yours = useMemo(() => (picked === null || doc === null || bar !== null ? null : markOf(picked, doc)), [picked, doc, bar]);
  const agent = useMemo(() => [...new Set(bar !== null ? [] : steps.flatMap((s) => (s.unanswered ? (s.record?.features ?? []) : [])).flatMap((f) => (f.change === "added" || f.change === "changed" ? [f.id] : [])))], [steps, bar]);
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewRef = useRef<PreviewView | null>(null);
  const sceneRef = useRef<{ part: string; scene: PartScene } | null>(null);
  const [shape, setShape] = useState<{ part: string; keys: string; scene: PartScene; bodies: readonly PartBodyMesh[]; over: readonly PartBodyMesh[] } | null>(null);
  const [backend, setBackend] = useState<PreviewBackend>("pending");
  const [basis, setBasis] = useState<CubeBasis>(() => cameraBasis(pose));
  /** What is on the canvas, once it has been drawn. */
  const [drawn, setDrawn] = useState<{ part: string; keys: string; box: PartScene["box"] } | null>(null);
  /** What is on show: with the change a dialog holds, or the part before it; as it stood at the bar; or as it is saved. */
  const part = doc?.part ?? null;
  const showing = useMemo((): Meshed | null => {
    if (part === null) return null;
    const { meshes: made } = (dialog === null ? rolled : ((dialog.preview ? (dialog.result ?? dialog.would) : null) ?? dialog.base)) ?? doc!;
    return { part, meshes: made };
  }, [part, doc, dialog?.preview, dialog?.result, dialog?.would, dialog?.base, rolled]);
  /** What is picked on, when that is another shape. A dialog's fields refer to the part before its feature. */
  const before = useMemo((): Meshed | null => (part === null || dialog?.base == null ? null : { part, meshes: dialog.base.meshes }), [part, dialog?.base]);
  const cache = useRef<MeshCache>(new Map());
  const meshes = usePartMeshes(httpBase, projectId, showing, meshDeps, cache);
  const under = usePartMeshes(httpBase, projectId, before, meshDeps, cache);
  const looks = useMemo(() => looksOf(doc?.appearances), [doc?.appearances]);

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
  // While the part before the change is on its way, what is drawn is picked on.
  const over = before === null ? null : under.phase === "ready" ? under.bodies : under.phase === "none" && meshKeys(before) === "" ? NOTHING : null;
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
    const scene = buildPartScene(bodies.bodies, over ?? bodies.bodies, looks);
    const same = sceneRef.current?.part === bodies.part;
    sceneRef.current = { part: bodies.part, scene };
    setShape({ part: bodies.part, keys: bodies.keys, scene, bodies: bodies.bodies, over: over ?? bodies.bodies });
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
  }, [bodies, over, looks, backend, meshes.phase, entry.id, entry.state]);

  useEffect(() => {
    viewRef.current?.setLook(lookOf(ui));
    // With no renderer the cube still turns to the view asked for.
    if (backend === "none") setBasis(cameraBasis(pose));
  }, [ui, pose, section.on, backend]);

  useEffect(() => {
    sceneRef.current?.scene.cut(section);
    viewRef.current?.invalidate();
  }, [section]);

  const index = useMemo(() => (shape === null ? null : buildTopoIndex(shape.over)), [shape?.over]);
  const drawnIndex = useMemo(() => (shape === null || shape.over === shape.bodies ? null : buildTopoIndex(shape.bodies)), [shape]);
  const own = doc === null ? null : meshKeys(doc);
  const draft = dialog === null || dialog.made === null ? null : { id: dialog.made, name: dialog.name };
  const draftId = draft?.id;
  const features = doc?.features;
  const model = useMemo((): PickModel | null => {
    if (shape === null || index === null || shape.part !== entry.id) return null;
    const list: { id: string; name: string }[] = [...(features ?? [])];
    // The new feature is named on its own faces before it is in the document.
    if (draft !== null && !list.some((f) => f.id === draft.id)) list.push(draft);
    // A body is named for the feature that began it, `f6`, or `f6.2` for a piece of it.
    const bodyName = (body: string): string => {
      const [id, piece] = body.split(".");
      const name = list.find((f) => f.id === id)?.name ?? "Body";
      return piece === undefined ? name : `${name}, body ${piece}`;
    };
    const said = makers?.part === shape.part ? makers.of : undefined;
    const words = (bodies: readonly PartBodyMesh[]) => topoWords(bodies, { features: list, bodyName, makers: said });
    return { part: shape.part, scene: shape.scene, bodies: shape.over, index, words: words(shape.over), drawn: drawnIndex === null ? null : { index: drawnIndex, words: words(shape.bodies) }, whole: dialog === null && shape.keys === own };
  }, [shape, index, drawnIndex, entry.id, features, makers, draftId, own, dialog === null]);

  // The part as it is saved, for what the agent's pane draws of it. It stays while something else is on show.
  useEffect(() => {
    if (model?.whole !== true) return;
    ui.setWhole({
      part: model.part,
      bodies: model.bodies,
      makerOf: (body, index) => model.words.of({ kind: "face", body, index, name: "" }).maker,
    });
  }, [ui, model]);
  useEffect(() => () => ui.setWhole(null), [ui]);

  // The rail names what a dialog refers to as the view does.
  useEffect(() => {
    ui.setNaming(
      model === null
        ? null
        : {
            of(kind, name) {
              const t = KINDS.includes(kind as TopoKind) ? topoOf(model.index, kind as TopoKind).find((x) => x.name === name) : undefined;
              return t === undefined ? null : model.words.full(t);
            },
            edgeAt: (at) => edgeAt(model.bodies, at),
            tightAt: (at) => model.words.tightAt(at),
          },
    );
    return () => ui.setNaming(null);
  }, [ui, model]);

  const handle = useMemo((): FeatureHandle | null => {
    if (dialog === null || doc === null || model === null || dialog.base === null) return null;
    const { index: at, words } = model.drawn ?? model;
    const made: THREE.Vector3[] = [];
    if (dialog.made !== null && dialog.result !== null && shape !== null) {
      const v = (mesh: PartBodyMesh["mesh"], i: number) => new THREE.Vector3().fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[i]!);
      for (const t of topoOf(at, "face")) {
        if (words.of(t).maker !== dialog.made) continue;
        const mesh = shape.bodies.find((b) => b.body === t.body)?.mesh;
        const f = mesh?.faces[t.index];
        if (mesh !== undefined && f !== undefined) for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++) made.push(v(mesh, i));
      }
    }
    // A size that does not build is drawn as the one that does; the handle and its tag are of what is drawn.
    const would = dialog.preview && dialog.result === null ? dialog.would : null;
    const shown = would === null ? dialog : { ...dialog, values: { ...dialog.values, [would.field]: would.value } };
    return featureHandle({ dialog: shown, typed: dialog, doc, base: model.bodies as readonly PartBodyMesh[], made, units });
  }, [dialog, doc, model, shape, units]);

  const [making, setMaking] = useState(false);
  const build = async (): Promise<void> => {
    setMaking(true);
    await store.getState().parts.buildHere(entry.id);
    setMaking(false);
  };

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
  const target = meshKeys(showing);
  // Rolled back to before the first solid, or with a dialog on a part that has none, there is nothing to draw and nothing is wrong.
  const other = dialog?.base ?? (dialog === null ? rolled : null);
  const shapeless = doc !== null && !building && entry.state === "current" && (other === null ? (bodiesOf(doc) ?? 0) === 0 : target === "");
  const error = docError ?? (meshes.phase === "error" ? meshes.message : null);
  const elsewhere = doc !== null && entry.state === "current" && !shapeless && target === "";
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
              : onScreen && drawn.keys === target
                ? "ready"
                : "loading";
  const count = doc === null ? null : other === null ? bodiesOf(doc) : other.bodies;
  const at0 = bar === null ? null : bar === "" ? "the start" : (features?.find((f) => f.id === bar)?.name ?? "");
  const range = drawn === null ? null : sectionRange(drawn.box, section.axis);
  const at = drawn === null ? 0 : sectionAt(drawn.box, section);
  const step = range === null ? 1 : sliderStep(range.max - range.min);

  return (
    <div className="rw-part-view" data-testid="parts.view" data-state={state} data-part={entry.id} data-backend={backend} data-showing={dialog !== null && !dialog.stale ? (!dialog.preview || (dialog.result ?? dialog.would) === null ? "before" : dialog.result !== null ? "preview" : "would") : bar === null ? "whole" : rolled?.after === bar ? "rolled" : "rolling"} data-section={section.on ? section.axis : "off"} data-section-at={section.on && drawn !== null ? at.toFixed(3) : undefined} aria-busy={state === "loading" || state === "building"}>
      <div className="rw-part-view__stage" ref={hostRef} data-stale={dialog === null && onScreen && (state === "building" || state === "loading") ? "true" : undefined}>
        <canvas ref={canvasRef} className="rw-part-view__canvas" tabIndex={0} role="application" aria-roledescription="3D view" aria-label={`${entry.name}${count === null ? "" : `, ${bodyCount(count)}`}. Arrow keys step through its faces and edges, Enter picks.`} />
        <PartPicking store={store} ui={ui} entry={entry} doc={doc} model={backend === "none" ? null : model} view={viewRef} host={hostRef} frame={basis} agent={agent} yours={yours} actions={{ fit }} />
        {handle !== null && <DragHandle store={store} view={viewRef} handle={handle} title={dialog?.form.fields.find((f) => f.key === handle.field)?.title ?? "Size"} frame={basis} />}
      </div>
      {dialog !== null && dialog.preview && !dialog.stale ? (
        <p className="rw-part-view__name" data-tone="warning" data-testid="parts.view.preview" role="status">
          <Icon name="alert" size={18} />
          {dialog.result === null && dialog.would !== null ? `Preview at ${dialog.would.value} · not applied` : "Preview · not applied"}
        </p>
      ) : (
        <p className="rw-part-view__name" data-testid="parts.view.name">
          <Icon name="part" size={18} />
          <span className="rw-part-view__title">{entry.name}</span>
          {dialog?.stale === true ? (
            <span className="rw-part-view__bodies">· as it is now</span>
          ) : dialog !== null ? (
            <span className="rw-part-view__bodies">· before {dialog.name}</span>
          ) : at0 !== null ? (
            <span className="rw-part-view__bodies" data-testid="parts.view.rolled">· rolled back to {at0}</span>
          ) : (
            count !== null && !building && <span className="rw-part-view__bodies">· {bodyCount(count)}</span>
          )}
        </p>
      )}
      <div className="rw-part-view__agent" role="status" data-testid="parts.view.agent" data-writing={writing ? "true" : undefined}>
        {writing && (
          <p className="rw-part-view__working">
            <span className="rw-part-view__beat" aria-hidden />
            Agent is working on this part
          </p>
        )}
      </div>
      <ViewCube basis={basis} onView={ui.look} />
      <div className="rw-part-view__foot">
        {why !== null && (
          <p className="rw-part-view__note rw-part-view__why" data-testid="parts.view.why" role="status">
            <Icon name="info" size={18} />
            {why}
          </p>
        )}
        {(state === "building" || (state === "loading" && dialog === null)) && (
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
            <span>This part was built on another computer, so its numbers are known here and its shape is not.</span>
            <button type="button" className="rw-button rw-button--small rw-part-view__build" data-testid="parts.view.build" disabled={making} onClick={() => void build()}>
              {making && <Icon name="spinner" size={14} className="rw-spin" />}
              {making ? "Building" : "Build it here"}
            </button>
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
          <p className="rw-parts-empty__title">{other === null ? "This part has no shape yet" : "Nothing solid is made up to here"}</p>
          {other === null && <p className="rw-parts-empty__hint">Ask the agent to draw it: say what it holds, its sizes, and where it sits in the rocket.</p>}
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
