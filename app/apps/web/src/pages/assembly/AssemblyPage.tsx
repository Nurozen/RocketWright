/**
 * Design > Assembly (concept 01, M1.50). Three slots the shell places:
 * the workspace (viewport + inspector), the toolbar row, and the Components
 * tree in the left rail. All three read one store, so a selection made in the
 * tree, the viewport, or a label shows up in the other two (C §5.1), and every
 * toolbar control drives `ui` state the viewport applies.
 */
import { useCallback, useMemo, useRef, useState, type ReactNode } from "react";
import type { EvaluatedModel, ViewId } from "@rw/contracts";
import { MENTION_EVENT } from "../../embed/mention.ts";
import { ADD_FIRST_PART, FIRST_PART_HINT, componentRef, useAppState, type AppStore, type Units } from "../../state/index.ts";
import { matchesRailSearch, NO_RAIL_MATCHES, useRailSearch } from "../../shell/railSearch.ts";
import { selectedComponentIds } from "../../state/slices/selection.ts";
import { Menu, MenuButton } from "../../ui/Menu.tsx";
import { AssemblyViewport } from "../../viewport/AssemblyViewport.tsx";
import { faceCorners, faceFrame, faceUnder, frameOfFace, type ComponentFaces } from "../../viewport/componentFaces.ts";
import type { FaceOf, MateTarget } from "../../viewport/mates.ts";
import type { EngineState, FitMargin } from "../../viewport/engine.ts";
import { isLit } from "../../viewport/night.ts";
import { CAP_PROXY_KINDS, type AssemblyModel } from "../../viewport/scene.ts";
import type { GlbDeps } from "../../viewport/glb-source.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { AddPartButton } from "./AddPartPopover.tsx";
import { AssemblyToolbar } from "./AssemblyToolbar.tsx";
import { DrawingDialog } from "./DrawingDialog.tsx";
import { thumbKey } from "../../render/thumbnails.ts";
import { ComponentTree, iconFor, LooseParts, matchingTreeRows, treeRows } from "./ComponentTree.tsx";
import { INSPECTOR_WIDTH, Inspector } from "./Inspector.tsx";
import { formatLength, inspectorView } from "./inspector-model.ts";
import { partMenuItems, treeMenuItems } from "./PartActions.tsx";
import { draftedReport } from "../../state/selectors.ts";
import { AssemblyStatus } from "./AssemblyStatus.tsx";
import { openPlacement } from "./openPlacement.ts";
import { looseParts, partMarks, usePartList } from "./partMarks.ts";
import { isEnd, mateWords } from "./placement.ts";
import { PLACEMENT_WIDTH, PlacementPanel } from "./PlacementPanel.tsx";
import { usePlacement } from "./usePlacement.ts";
import type { MatePick, Station } from "../../viewport/PlacementMarks.tsx";
import { openExportPart } from "./quickExport.ts";
import "./assembly.css";

export interface AssemblySlots {
  content: ReactNode;
  toolbar: ReactNode;
  nav: ReactNode;
  navAdd: ReactNode;
}

export function assemblySlots(store: AppStore, glbDeps: GlbDeps, client: RpcLike | null = null, httpBase = "", faces: ComponentFaces | null = null): AssemblySlots {
  return {
    content: <AssemblyWorkspace store={store} glbDeps={glbDeps} faces={faces} />,
    toolbar: <AssemblyToolbarSlot store={store} client={client} httpBase={httpBase} />,
    nav: <ComponentTreeSlot store={store} />,
    navAdd: <AddPartButton store={store} />,
  };
}

const holdsMotor = (c: { shape: { type: string } }): boolean => c.shape.type === "inner_tube" && (c.shape as { motor_mount?: boolean }).motor_mount === true;

/** Inspector strip inset: width plus its 8 px margin. */
const INSPECTOR_INSET = INSPECTOR_WIDTH + 8;

/**
 * Page 01's fit margins: a little tighter than the viewport default, so the
 * exploded stack (whose gaps keep every pair clear on screen) stays as chunky
 * as concept 01; the right keeps room for the one-sided leader labels.
 */
export const ASSEMBLY_FIT_MARGIN: FitMargin = { left: 20, top: 12, right: 22, bottom: 24, labelRoom: 0.12 };

/** Sends a component to the chat composer as an `@` mention chip. */
export function mentionInChat(id: string, label: string): void {
  window.dispatchEvent(new CustomEvent(MENTION_EVENT, { detail: { ref: componentRef(id), label } }));
}

export function AssemblyWorkspace({ store, glbDeps, faces = null }: { store: AppStore; glbDeps: GlbDeps; faces?: ComponentFaces | null }) {
  // D5: the viewport meshes the committed model (the sidecar's mirror) with
  // rw-wasm; while a draft is open it meshes the wasm preview instead (I4).
  const committed = useAppState(store, (s) => s.project.snapshot?.evaluated ?? null);
  const preview = useAppState(store, (s) => s.draft.preview);
  const check = useAppState(store, (s) => s.project.snapshot?.check ?? null);
  const ui = useAppState(store, (s) => s.ui);
  const refs = useAppState(store, (s) => s.selection.refs);
  const files = useAppState(store, (s) => s.project.snapshot?.files.files);
  const selected = useMemo(() => selectedComponentIds(refs), [refs]);
  const placement = usePlacement(store, faces);
  const { allFaces, value: place } = placement ?? { allFaces: undefined, value: undefined };
  const onFace = useMemo(() => {
    const face = place?.on.face === undefined ? undefined : allFaces?.known.get(place.on.component)?.faces.find((f) => f.name === place.on.frame);
    return face === undefined ? null : faceFrame(face);
  }, [place, allFaces]);
  const evaluated = (preview ?? committed) as EvaluatedModel | null;
  const along = place === undefined || isEnd(place.frame);
  const faceOf = useCallback<FaceOf>(
    (c, point, normal) => {
      const set = allFaces?.known.get(c.id);
      if (set === undefined) allFaces?.want(c.id);
      const i = set?.mesh == null ? null : faceUnder(set.mesh, point, normal);
      const face = i === null ? undefined : set!.faces.find((f) => f.name === set!.mesh!.faces[i]!.name);
      if (face?.frame == null) return null;
      const frame = frameOfFace(c, face, along);
      return frame !== null ? { component: c.id, frame } : { component: c.id, frame: face.name, face: face.label };
    },
    [allFaces, along],
  );
  const corners = useCallback(
    (t: MateTarget) => {
      const mesh = allFaces?.known.get(t.component)?.mesh;
      const i = mesh?.faces.findIndex((f) => f.name === t.frame) ?? -1;
      return i < 0 ? null : faceCorners(mesh!, i);
    },
    [allFaces],
  );
  const placing = placement?.id ?? null;
  const mateOn = placement?.value.on.component;
  // Close up on what is placed and what it is on; to pick what it goes on, and when the person asks, all of the rocket.
  const [wholeFor, setWholeFor] = useState<string | null>(null);
  if (placing === null && wholeFor !== null) setWholeFor(null);
  const near = placing !== null && ui.section && placement?.armed !== true && wholeFor !== placing;
  const skip = placement?.skip;
  const focus = useMemo(() => (near ? [placing!, ...(mateOn === undefined ? [] : [mateOn])] : null), [near, placing, mateOn]);
  // What is drawn as its contents has no cut face: whole, it is not taken for an empty shell. It is often what a part must stay clear of.
  const soft = useMemo(() => (evaluated?.components ?? []).filter((c) => CAP_PROXY_KINDS.has(c.shape.type)).map((c) => c.id), [evaluated]);
  const uncut = useMemo(() => (placing === null ? [] : [...new Set([...(skip ?? []), ...soft])]), [placing, skip, soft]);
  const state: EngineState = useMemo(
    () => ({
      view: ui.view,
      explode: ui.explode,
      explodeAnimate: ui.explodeAnimate,
      section: ui.section,
      sectionAt: ui.sectionAt,
      showInternals: ui.showInternals,
      shadows: ui.shadows,
      look: ui.look,
      brightness: ui.brightness,
      hidden: ui.hidden,
      selected,
      focus,
      uncut,
    }),
    [ui.view, ui.explode, ui.explodeAnimate, ui.section, ui.sectionAt, ui.showInternals, ui.shadows, ui.look, ui.brightness, ui.hidden, selected, focus, uncut],
  );
  const first = selected[0] ?? null;
  const view = useMemo(() => (first === null ? null : inspectorView(first, evaluated, check, ui.units, files)), [first, evaluated, check, ui.units, files]);
  const cardUrl = useAppState(store, (s) => (first === null ? undefined : s.thumbs.urls[thumbKey(first, "card")]));
  const firstComponent = first === null ? undefined : evaluated?.components.find((c) => c.id === first);
  // Night needs a rocket with a light of its own; any other stays in the studio, and its panel where it is.
  const [lit, setLit] = useState(false);
  const cornerFree = lit && ui.look === "night" && view === null && placement === null;
  const thumb = firstComponent ? { url: cardUrl, icon: iconFor(firstComponent as Parameters<typeof iconFor>[0]) } : null;
  const noParts = evaluated?.components.length === 0;
  // The committed model: a part that exists only in an unsaved preview cannot be renamed or deleted yet.
  const actionItems = first === null || committed === null || !committed.components.some((c) => c.id === first) ? null : partMenuItems(store, committed.components, first);
  const draft = useAppState(store, (s) => s.draft);
  const drafted = check === null || draft.ops.length === 0 || (draft.previewCheck === null && draft.delta === null) ? null : draftedReport(check, draft);
  const mate: MatePick | null =
    placement === null
      ? null
      : {
          armed: placement.armed,
          skip: placement.skip,
          on: placement.value.on,
          faceAt: onFace,
          faceOf,
          corners,
          words: (t) => {
            const w = mateWords(placement.files, placement.components, t);
            return `${w.part} · ${w.frame}`;
          },
          onPick: placement.placeOn,
        };
  // Where the balance goes is what a placement is judged by, so it is drawn while one is open.
  const stations: Station[] =
    placement === null || check === null
      ? []
      : [
          { id: "cg", label: "CG", x: (drafted ?? check).mass.cg, was: drafted !== null ? check.mass.cg : undefined },
          { id: "cp", label: "CP", x: (drafted ?? check).aero.cp },
        ];
  // What is being placed, what it is on, the other custom parts, and what fills the rocket: every ring and button by name would hide them.
  const labelled = useMemo(() => {
    if (placing === null) return null;
    return new Set((evaluated?.components ?? []).filter((c) => c.shape.type === "part" || c.id === mateOn || c.shape.type === "parachute" || holdsMotor(c)).map((c) => c.id));
  }, [evaluated, placing, mateOn]);
  // The view draws the motor in its mount, and that is what is seen of the two.
  const named = useMemo(() => (placing === null ? undefined : new Map((evaluated?.components ?? []).map((c) => [c.id, holdsMotor(c) ? "Motor" : c.name]))), [evaluated, placing]);
  const custom = committed?.components.some((c) => c.shape.type === "part") === true;
  const ref = useRef<HTMLDivElement>(null);
  // Read at framing time (layout is current then), not tracked: the camera does not chase the inspector.
  const measureInsetHeight = useCallback(() => {
    const el = ref.current?.querySelector<HTMLElement>('[data-testid="inspector"], [data-testid="placement"]');
    return el ? el.offsetTop + el.offsetHeight : undefined;
  }, []);
  const watchInset = useCallback((changed: () => void) => {
    const el = ref.current?.querySelector<HTMLElement>('[data-testid="placement"]');
    if (el == null || typeof ResizeObserver === "undefined") return () => undefined;
    const watch = new ResizeObserver(changed);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  const noteModel = useCallback((m: AssemblyModel | null) => setLit(isLit(m)), []);
  return (
    <div className="rw-asm" data-testid="assembly">
      <div className="rw-asm__stage" ref={ref}>
        <AssemblyViewport
          state={state}
          evaluated={evaluated as Parameters<typeof AssemblyViewport>[0]["evaluated"]}
          glbDeps={glbDeps}
          insetRight={placement === null ? INSPECTOR_INSET : PLACEMENT_WIDTH + 8}
          insetOpen={!cornerFree}
          measureInsetHeight={measureInsetHeight}
          watchInset={watchInset}
          onModel={noteModel}
          fitMargin={ASSEMBLY_FIT_MARGIN}
          labelOnly={labelled}
          {...(named === undefined ? {} : { labelNames: named })}
          placing={placing}
          onWhole={ui.section && placement?.armed !== true ? (whole) => setWholeFor(whole ? placing : null) : undefined}
          mate={mate}
          stations={stations}
          onMention={mentionInChat}
          onSectionAt={(sectionAt) => store.getState().ui.setView({ sectionAt })}
          onLook={(v) => store.getState().ui.setView(v)}
          formatLength={(m) => formatLength(m, ui.units)}
          onPick={(id) => store.getState().selection.select(id === null ? [] : [componentRef(id)], "viewport")}
        />
        {noParts && (
          <div className="rw-first-part" data-testid="viewport.empty">
            <p className="rw-first-part__title">{ADD_FIRST_PART}</p>
            <p className="rw-first-part__hint">{FIRST_PART_HINT}</p>
          </div>
        )}
        {placement?.armed === true && (
          <p className="rw-asm-picking" data-testid="placement.picking" role="status">
            Click what {placement.name} goes on: a face, an axis or a mate frame. Escape stops.
          </p>
        )}
        {placement !== null ? (
          <PlacementPanel store={store} open={placement} />
        ) : (
          <Inspector
            view={view}
            thumb={thumb}
            noParts={noParts}
            away={cornerFree}
            onOpenCard={() => store.getState().ui.navigate("components")}
            onExportPart={actionItems === null || first === null ? undefined : () => openExportPart(store, first)}
            actions={
              actionItems === null ? undefined : (
                <>
                  {firstComponent?.shape.type === "part" && (
                    <button type="button" className="rw-button rw-inspector__placement" data-testid="insp.placement" onClick={() => void openPlacement(store, { id: first! })}>
                      Placement…
                    </button>
                  )}
                  <MenuButton testId="insp.actions" label="Part actions" items={actionItems}>
                    Part actions
                  </MenuButton>
                </>
              )
            }
          />
        )}
      </div>
      {custom && <AssemblyStatus store={store} components={committed!.components} />}
    </div>
  );
}

export function AssemblyToolbarSlot({ store, client = null, httpBase = "" }: { store: AppStore; client?: RpcLike | null; httpBase?: string }) {
  const ui = useAppState(store, (s) => s.ui);
  const projectId = useAppState(store, (s) => s.project.projectId);
  const [drawing, setDrawing] = useState(false);
  const set = (v: Parameters<typeof ui.setView>[0]) => store.getState().ui.setView(v);
  return (
    <>
      <AssemblyToolbar
        view={ui.view}
        explode={ui.explode}
        section={ui.section}
        showInternals={ui.showInternals}
        shadows={ui.shadows}
        units={ui.units}
        onView={(view: ViewId) => set({ view })}
        onExplode={(explode, animate) => set({ explode, animate: animate === true })}
        onSection={(section) => set({ section })}
        onShowInternals={(showInternals) => set({ showInternals })}
        onShadows={(shadows) => set({ shadows })}
        onUnits={(u: Units) => void store.getState().ui.setProjectUnits(u)}
        onDrawing={client !== null && projectId !== null ? () => setDrawing(true) : undefined}
      />
      {drawing && client !== null && projectId !== null && <DrawingDialog client={client} projectId={projectId} httpBase={httpBase} onClose={() => setDrawing(false)} />}
    </>
  );
}

export function ComponentTreeSlot({ store }: { store: AppStore }) {
  const components = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const hidden = useAppState(store, (s) => s.ui.hidden);
  const refs = useAppState(store, (s) => s.selection.refs);
  const [collapsed, setCollapsed] = useState<readonly string[]>([]);
  const [menu, setMenu] = useState<{ id: string; at: { x: number; y: number; band: { top: number; bottom: number } } } | null>(null);
  const thumbs = useAppState(store, (s) => s.thumbs.urls);
  const query = useRailSearch();
  usePartList(store);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated ?? null);
  const history = useAppState(store, (s) => s.project.snapshot?.history ?? null);
  const list = useAppState(store, (s) => s.parts.list);
  const placing = useAppState(store, (s) => (s.ui.placing !== null && "document" in s.ui.placing ? s.ui.placing.document : null));
  const marks = useMemo(() => partMarks(evaluated, list, history), [evaluated, list, history]);
  const loose = useMemo(() => looseParts(evaluated?.components ?? [], list, history).filter((p) => matchesRailSearch(p.name, query)), [evaluated, list, history, query]);
  const rows = useMemo(() => {
    // A search looks inside collapsed parts too.
    const all = treeRows(components ?? [], hidden, selectedComponentIds(refs), query === "" ? collapsed : []).map((r) => {
      const url = thumbs[thumbKey(r.id)];
      const custom = marks.get(r.id);
      return { ...r, ...(url === undefined ? {} : { thumb: url }), ...(custom === undefined ? {} : { custom }) };
    });
    return matchingTreeRows(all, query);
  }, [components, hidden, refs, collapsed, thumbs, query, marks]);
  // The rail hides its own empty text for a page-owned tree (LeftRail `navBody`).
  if (components?.length === 0) {
    return (
      <p className="rw-rail__empty" data-testid="tree.empty">
        {ADD_FIRST_PART}. {FIRST_PART_HINT}
      </p>
    );
  }
  if (rows.length === 0 && loose.length === 0 && query !== "") return <p className="rw-rail__empty" data-testid="tree.no-match">{NO_RAIL_MATCHES}</p>;
  return (
    <>
      <ComponentTree
        rows={rows}
        onSelect={(id, additive) => {
          const ref = componentRef(id);
          const cur = store.getState().selection.refs.filter((r) => r.startsWith("rw:c/"));
          const next = !additive ? [ref] : cur.includes(ref) ? cur.filter((r) => r !== ref) : [...cur, ref];
          store.getState().selection.select(next, "tree");
        }}
        onToggleHidden={(id) => store.getState().ui.toggleHidden(id)}
        onToggleCollapsed={(id) => setCollapsed((c) => (c.includes(id) ? c.filter((x) => x !== id) : [...c, id]))}
        onContextMenu={(id, at) => {
          // A right-click outside the selection retargets it, so the inspector and viewport show the part the menu acts on.
          const ref = componentRef(id);
          if (!store.getState().selection.refs.includes(ref)) store.getState().selection.select([ref], "tree");
          setMenu({ id, at });
        }}
      />
      <LooseParts parts={loose} placing={placing} onPlace={(document) => void openPlacement(store, { document })} />
      <Menu open={menu !== null} anchor={menu?.at ?? null} onClose={() => setMenu(null)} items={menu === null ? [] : treeMenuItems(store, components ?? [], menu.id)} label="Part actions" testId="tree.context-menu" />
    </>
  );
}
