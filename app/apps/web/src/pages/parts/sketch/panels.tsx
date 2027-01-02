/** The forms of the tools that want more than places: how many sides, which words, what of the part or the rocket, which file. */
import type { schema } from "@rw/contracts";
import { useEffect, useId, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Icon } from "../../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../../state/store.ts";
import type { SketchMode } from "../../../state/types.ts";
import { projectIn, reword, takeTool, wordingOf, type Deck } from "./commands.ts";
import { boxOf, drawIn, moved, runOf, type FileDrawing } from "./files/curves.ts";
import { readDrawing, TAKES } from "./files/read.ts";
import { curvePoints } from "./geom.ts";
import { emptySketch, type P2, type SketchFields } from "./model.ts";
import { outlineName, projectable } from "./onBase.ts";
import { useSketchUi, type Wording } from "./sketchUi.ts";
import { TOOLS, type SketchTool } from "./tools.ts";
import { sizeWords } from "./values.ts";

const toView = (el: Element): void => el.closest(".rw-part-view__stage")?.querySelector("canvas")?.focus({ preventScroll: true });

function Panel({ deck, tool, why, onSubmit, children }: { deck: Deck; tool: SketchTool; why: string | null; onSubmit?: (() => void) | undefined; children: ReactNode }) {
  const t = TOOLS[tool]!;
  return (
    <form
      className="rw-sketch__form"
      data-sketch-ui
      data-sketch-panel
      data-testid="sketch.panel"
      data-tool={tool}
      aria-label={t.title}
      noValidate
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        if (onSubmit === undefined) toView(e.currentTarget);
        else onSubmit();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        toView(e.currentTarget);
        takeTool(deck, "select");
      }}
    >
      <h3>
        <Icon name={t.icon} size={18} />
        {t.title}
      </h3>
      {children}
      {why !== null && (
        <p className="rw-sketch__why" role="alert" data-testid="sketch.panel.why">
          {why}
        </p>
      )}
    </form>
  );
}

function Field({ name, title, value, onChange, first = false }: { name: string; title: string; value: string; onChange: (v: string) => void; first?: boolean }) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (first) input.current?.focus();
    if (first) input.current?.select();
  }, [first]);
  return (
    <label className="rw-feature-field__row">
      <span className="rw-feature-field__label">{title}</span>
      <span className="rw-feature-field__size">
        <input ref={input} className="rw-feature-field__input" data-testid={`sketch.panel.${name}`} spellCheck={false} autoComplete="off" value={value} onFocus={(e) => e.currentTarget.select()} onChange={(e) => onChange(e.currentTarget.value)} />
      </span>
    </label>
  );
}

function Choice({ name, title, value, options, onChange }: { name: string; title: string; value: string; options: readonly { value: string; label: string }[]; onChange: (v: string) => void }) {
  return (
    <label className="rw-feature-field__row">
      <span className="rw-feature-field__label">{title}</span>
      <span className="rw-select rw-select--native">
        <select data-testid={`sketch.panel.${name}`} value={value} onChange={(e) => onChange(e.currentTarget.value)}>
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
        <Icon name="chevron-down" size={14} />
      </span>
    </label>
  );
}

// ---- a polygon's sides, a text's words ------------------------------------------------

/** The font that comes with RocketWright. It has no bold letters, and none are made up. */
const SHIPPED = "Liberation Sans";

/** It, and the font files of the project. */
function useFonts(store: AppStore): readonly { value: string; label: string }[] {
  const [own, setOwn] = useState<readonly { value: string; label: string }[]>([]);
  useEffect(() => {
    let live = true;
    void store
      .getState()
      .project.searchLibrary({ kind: "font" })
      .then((out) => live && setOwn(out.items.flatMap((i) => {
        const font = (i.data as { font?: unknown } | null)?.font;
        return typeof font === "string" ? [{ value: font, label: i.name }] : [];
      })))
      // The one that is always there does.
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [store]);
  return [{ value: SHIPPED, label: SHIPPED }, ...own];
}

const ALIGN = [
  { value: "left", label: "Left" },
  { value: "center", label: "Centre" },
  { value: "right", label: "Right" },
];

function Lettering({ store, w, put, first }: { store: AppStore; w: Wording; put: (change: Partial<Wording>) => void; first: boolean }) {
  const fonts = useFonts(store);
  // One that the project has no more is still what the text says.
  const all = fonts.some((f) => f.value === w.font) ? fonts : [...fonts, { value: w.font, label: w.font.replace(/^.*\//, "") }];
  return (
    <>
      <Field name="text" title="Text" value={w.text} onChange={(text) => put({ text })} first={first} />
      <Choice name="font" title="Font" value={w.font} options={all} onChange={(font) => put(font === SHIPPED ? { font, bold: false } : { font })} />
      <Field name="height" title="Capitals" value={w.height} onChange={(height) => put({ height })} />
      <Choice name="align" title="Align" value={w.align} options={ALIGN} onChange={(align) => put({ align: align as Wording["align"] })} />
      <Field name="turn" title="Turned by" value={w.turn} onChange={(turn) => put({ turn })} />
      <span className="rw-sketch__flags">
        {/* A text a file asks for in bold of the shipped font is refused: the tick is there to take it back. */}
        {(["bold", "italic"] as const).filter((k) => k === "italic" || w.bold || w.font !== SHIPPED).map((k) => (
          <label key={k} className="rw-feature-field__flag">
            <input type="checkbox" data-testid={`sketch.panel.${k}`} checked={w[k]} onChange={(e) => put({ [k]: e.currentTarget.checked })} />
            {k === "bold" ? "Bold" : "Italic"}
          </label>
        ))}
      </span>
    </>
  );
}

/** For what the next click draws. */
export function WordingPanel({ deck }: { deck: Deck }) {
  const { tool, wording, wordingWhy } = useSketchUi(deck.ui);
  const put = (change: Partial<Wording>): void => deck.ui.set({ wording: { ...wording, ...change }, wordingWhy: null });
  return (
    <Panel deck={deck} tool={tool} why={wordingWhy}>
      {tool === "polygon" ? <Field name="sides" title="Sides" value={wording.sides} onChange={(sides) => put({ sides })} /> : <Lettering store={deck.store} w={wording} put={put} first />}
    </Panel>
  );
}

/** For a text that is there and picked. */
export function TextPanel({ deck, id, sketch }: { deck: Deck; id: string; sketch: SketchMode & { fields: SketchFields } }) {
  const entity = sketch.fields.entities.find((e) => e.id === id)!;
  const { wording } = useSketchUi(deck.ui);
  const [w, setW] = useState(() => wordingOf(entity, wording));
  const [why, setWhy] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Undone, or changed by somebody else.
  useEffect(() => setW(wordingOf(entity, wording)), [entity]);
  const apply = async (): Promise<void> => {
    if (busy) return;
    setBusy(true);
    setWhy(await reword(deck, id, w));
    setBusy(false);
  };
  return (
    <Panel deck={deck} tool="text" why={why} onSubmit={() => void apply()}>
      <Lettering store={deck.store} w={w} put={(change) => (setWhy(null), setW({ ...w, ...change }))} first={false} />
      <button type="submit" className="rw-button rw-button--primary rw-button--small" data-testid="sketch.panel.apply" disabled={busy || sketch.stale}>
        {busy ? "Working it out" : "Apply"}
      </button>
    </Panel>
  );
}

// ---- what is there already --------------------------------------------------------------

/** What is not offered, once for each reason. */
function leftWords(left: readonly schema.ComponentUnseen[]): string[] {
  const why = new Map<string, number>();
  for (const l of left) why.set(l.why, (why.get(l.why) ?? 0) + 1);
  return [...why].map(([w, n]) => `${n} left out: ${w}${/[.!?]$/.test(w) ? "" : "."}`);
}

export function ProjectPanel({ deck, why }: { deck: Deck; why: string | null }) {
  const { store, ui } = deck;
  const components = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const list = useMemo(() => projectable(components ?? []), [components]);
  const on = useAppState(store, (s) => JSON.stringify(s.parts.sketch?.fields?.on ?? null));
  const [of, setOf] = useState("");
  /** Null while the answer is on its way. */
  const [found, setFound] = useState<schema.ComponentOutlinesOut | { why: string } | null>(null);
  const [said, setSaid] = useState<string | null>(null);

  useEffect(() => {
    setSaid(null);
    setFound(null);
    if (of === "") return;
    let live = true;
    void store
      .getState()
      .parts.outlinesOf(of)
      .then((out) => live && setFound(out));
    return () => {
      live = false;
      ui.set({ ghost: null });
    };
  }, [of, on, store, ui]);

  const name = list.find((c) => c.id === of)?.name ?? "";
  return (
    <Panel deck={deck} tool="project" why={said ?? why}>
      <p>Click an edge, a corner or a flat face of the part. It stays where that is, and goes with it.</p>
      {list.length > 0 && <Choice name="component" title="Rocket" value={of} options={[{ value: "", label: "Choose…" }, ...list.map((c) => ({ value: c.id, label: c.name }))]} onChange={setOf} />}
      {of !== "" && (
        <ul className="rw-sketch__found" data-testid="sketch.panel.found" data-done={found !== null ? "true" : undefined}>
          {found === null ? (
            <li className="rw-sketch__looking">Looking at {name}…</li>
          ) : "why" in found ? (
            <li className="rw-sketch__looking" data-testid="sketch.panel.none">{found.why}</li>
          ) : (
            <>
              {found.outlines.map((o) => {
                const show = (): void => ui.set({ ghost: o.curves.map(curvePoints) });
                const hide = (): void => ui.set({ ghost: null });
                return (
                  <li key={`${o.kind} ${o.name}`}>
                    <button
                      type="button"
                      className="rw-button rw-button--small"
                      data-testid="sketch.panel.outline"
                      onPointerEnter={show}
                      onPointerLeave={hide}
                      onFocus={show}
                      onBlur={hide}
                      onClick={() => {
                        hide();
                        void projectIn(deck, { [o.kind]: o.name, component: of }, true).then(setSaid);
                      }}
                    >
                      <Icon name="plus" size={14} />
                      {outlineName(o)}
                    </button>
                  </li>
                );
              })}
              {found.outlines.length === 0 && (
                <li className="rw-sketch__looking" data-testid="sketch.panel.none">
                  Nothing of {name} can be seen from this sketch.
                </li>
              )}
              {leftWords(found.left ?? []).map((w) => (
                <li key={w} className="rw-sketch__looking" data-testid="sketch.panel.unseen">
                  {w}
                </li>
              ))}
            </>
          )}
        </ul>
      )}
    </Panel>
  );
}

// ---- a drawing from a file -------------------------------------------------------------

const UNITS = [
  { value: "1", label: "Millimetres" },
  { value: "10", label: "Centimetres" },
  { value: "1000", label: "Metres" },
  { value: "25.4", label: "Inches" },
  { value: "304.8", label: "Feet" },
];

export function ImportPanel({ deck, onDone }: { deck: Deck; onDone: () => void }) {
  const { store, ui } = deck;
  const units = useAppState(store, (s) => s.ui.units);
  const { construction } = useSketchUi(ui);
  const ids = useId();
  const [file, setFile] = useState<{ name: string; text: string; own: string; got: FileDrawing } | null>(null);
  const [unit, setUnit] = useState("1");
  const [where, setWhere] = useState<"middle" | "file">("middle");
  const [why, setWhy] = useState<string | null>(null);
  const choose = useRef<HTMLInputElement>(null);
  useEffect(() => choose.current?.focus(), []);

  // How closely its curves are followed is a matter of mm, so it is read again for another unit.
  const read = useMemo((): { got: FileDrawing } | { why: string } | null => {
    if (file === null || unit === file.own) return file;
    try {
      return { got: readDrawing(file.name, file.text, Number(unit)) };
    } catch (e) {
      return { why: e instanceof Error ? e.message : String(e) };
    }
  }, [file, unit]);
  const got = read !== null && "got" in read ? read.got : null;
  const placed = useMemo(() => {
    if (got === null) return null;
    const k = Number(unit);
    const box = boxOf(got.curves)!;
    const by: P2 = where === "file" ? [0, 0] : [(-k * (box.min[0] + box.max[0])) / 2, (-k * (box.min[1] + box.max[1])) / 2];
    const curves = got.curves.map((c) => moved(c, k, by));
    return { curves, small: drawIn(emptySketch({ plane: "xy" }), curves, false).small, size: [k * (box.max[0] - box.min[0]), k * (box.max[1] - box.min[1])] as const, off: k * got.off };
  }, [got, unit, where]);
  useEffect(() => {
    ui.set({ ghost: placed === null ? null : placed.curves.map(runOf) });
    return () => ui.set({ ghost: null });
  }, [ui, placed]);

  const take = async (f: File | undefined): Promise<void> => {
    if (f === undefined) return;
    setWhy(null);
    try {
      const text = await f.text();
      const got = readDrawing(f.name, text);
      const own = UNITS.find((u) => Number(u.value) === (got.unit ?? 1))?.value ?? String(got.unit);
      setFile({ name: f.name, text, own, got });
      setUnit(own);
    } catch (e) {
      setFile(null);
      setWhy(e instanceof Error ? e.message : String(e));
    }
  };
  const bring = (): void => {
    const fields = store.getState().parts.sketch?.fields;
    if (placed === null || fields == null) return;
    takeTool(deck, "select");
    void store.getState().parts.draw(drawIn(fields, placed.curves, construction).fields);
    onDone();
  };
  const svg = file !== null && /\.svg$/i.test(file.name);
  const left = [...(got?.left ?? []), ...(placed === null || placed.small === 0 ? [] : [`${placed.small} too small to draw`])];
  const own = UNITS.some((u) => u.value === unit) ? UNITS : [...UNITS, { value: unit, label: `${unit} mm` }];
  return (
    <Panel deck={deck} tool="import" why={why ?? (read !== null && "why" in read ? read.why : null)} onSubmit={placed === null ? undefined : bring}>
      <label className="rw-button rw-button--small rw-sketch__choose" htmlFor={`${ids}file`}>
        <Icon name="folder" size={14} />
        {file === null ? "Choose a file…" : file.name}
      </label>
      <input ref={choose} id={`${ids}file`} className="rw-sketch__file" type="file" accept={TAKES} data-testid="sketch.panel.file" aria-label="DXF or SVG file" onChange={(e) => void take(e.currentTarget.files?.[0])} />
      {file === null ? (
        <p>Lines, circles, arcs, ellipses and splines come in as they are drawn, with nothing constrained.</p>
      ) : (
        <>
          {placed !== null && <p data-testid="sketch.panel.what">
            {placed.curves.length - placed.small === 1 ? "1 curve" : `${placed.curves.length - placed.small} curves`}, {sizeWords(placed.size[0], "length", units)} × {sizeWords(placed.size[1], "length", units)}
          </p>}
          {!svg && <Choice name="unit" title="Drawn in" value={unit} options={own} onChange={setUnit} />}
          {!svg && file.got.unit === null && <p>The file does not say what it is drawn in.</p>}
          <Choice name="where" title="Place" value={where} options={[{ value: "middle", label: "On the origin" }, { value: "file", label: "As in the file" }]} onChange={(v) => setWhere(v as typeof where)} />
          {placed !== null && placed.off > 5e-4 && <p data-testid="sketch.panel.off">Its freeform curves are followed to {Number(placed.off.toPrecision(1))} mm.</p>}
          {left.length > 0 && <p data-testid="sketch.panel.left">Left out: {left.join(", ")}.</p>}
          <button type="submit" className="rw-button rw-button--primary rw-button--small" data-testid="sketch.panel.apply" disabled={placed === null}>
            Bring it in
          </button>
        </>
      )}
    </Panel>
  );
}
