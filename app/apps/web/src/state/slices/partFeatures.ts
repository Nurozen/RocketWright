/**
 * `parts`, the features of the open part: the rollback bar, the feature
 * dialog, and the changes made to one feature. Each change is one
 * `part.edit`. What rolling back and a dialog show is a dry run of the same
 * tool with the later features switched off, so the shape is always the
 * session's and nothing is written until the person says so.
 */
import type { schema } from "@rw/contracts";
import { cannotSay, changedFields, clearedFields, featureForm, formProblems, isRequired, newValues, refKey, refsOf, refTarget, shownFields, words, writtenFields, type FeatureForm, type FormField, type Ref, type Values } from "../../pages/parts/featureForm.ts";
import { explain, fixed, fixText, refusalText, sentence, type Failure } from "../../pages/parts/featureText.ts";
import type { PartDoc, PartFeature } from "../../pages/parts/model.ts";
import { withParams } from "../../pages/parts/paramNames.ts";
import type { Topo } from "../../viewport/topo.ts";
import { isTouched } from "./partSketch.ts";
import type { DeepReadonly, FeatureDialog, PartFeatures, PartShape, PartsSlice, SketchMode, SliceCtx, Units } from "../types.ts";
import { callFailure, failureText, isConflict, isNotKept, NOT_KEPT } from "../writeWords.ts";

export const EMPTY_FEATURES = { bar: null, rolled: null, rolling: false, dialog: null, drafts: {}, kinds: null } as const;

/** The dialog holds something the person would miss: a new feature, or a change to one. */
export const isDraft = (d: FeatureDialog, units: Units): boolean => d.feature === null || Object.keys(changedFields(d.form, d.values, d.was, units)).length > 0;

/** The feature a draft changes was deleted, and it had what a dialog cannot say (a sketch its drawing), so it cannot be made again from here. */
export const beyondReach = (d: FeatureDialog, doc: PartDoc): boolean => d.feature !== null && !doc.features.some((f) => f.id === d.feature) && d.form.beyond.some((key) => d.was[key] !== undefined);

type Begun = DeepReadonly<Pick<PartsSlice, "dialog" | "drafts" | "sketch" | "sketches">>;
/** The features and drawings that are in this window alone, on screen or left open on another part. The one word for what of a part is not saved. */
export function unsavedParts({ dialog, drafts, sketch, sketches }: Begun, units: Units): { part: string; name: string }[] {
  const open = [dialog !== null && isDraft(dialog as FeatureDialog, units) ? dialog : null, sketch !== null && isTouched(sketch as SketchMode) ? sketch : null];
  return [...open.filter((d) => d !== null), ...Object.values(drafts).map((d) => d.dialog), ...Object.values(sketches)].map(({ part, name }) => ({ part, name }));
}

/** The parts with unsaved features or drawings, on screen or not. */
export const draftedParts = (of: Begun, units: Units): string[] => [...new Set(unsavedParts(of, units).map((d) => d.part))].sort();

/** Where a new feature goes: at the rollback bar. */
export function placeAtBar(features: readonly PartFeature[], bar: string | null): Record<string, string> {
  const first = features[0]?.id;
  return bar === null ? {} : bar !== "" ? { after: bar } : first === undefined ? {} : { before: first };
}

/** The first of "Sketch 1", "Sketch 2", ... that no feature has. */
export function freeName(features: readonly PartFeature[], title: string): string {
  const names = new Set(features.map((f) => f.name));
  let n = 1;
  while (names.has(`${title} ${n}`)) n++;
  return `${title} ${n}`;
}

/** A typed value is tried once the person has stopped for this long (ms). */
const TRY_AFTER_MS = 120;

const PICKABLE = new Set(["face", "edge", "vertex", "body", "sketch_curve", "sketch_point"]);
/** The features that stand for a reference of their own. */
const OF_KIND: Record<string, string> = { plane: "plane", axis: "axis", point: "point", mate_frame: "frame" };

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const ops = (list: readonly Record<string, unknown>[]): schema.PartOp[] => list as unknown as schema.PartOp[];

/** The place of the last feature that stands above the bar; -1 when none does. */
export const barIndex = (features: readonly PartFeature[], bar: string | null): number => (bar === null ? features.length - 1 : features.findIndex((f) => f.id === bar));

const suppressed = (features: readonly PartFeature[]): Record<string, unknown>[] => features.filter((f) => f.status !== "suppressed").map((f) => ({ op: "suppress_feature", feature: f.id }));

/** The fields of a feature that its form shows. */
const saved = (form: FeatureForm, fields: Values): Values => Object.fromEntries(form.fields.flatMap((f) => (fields[f.key] === undefined ? [] : [[f.key, fields[f.key]]])));

/** The field picks go into at first: one that still wants something, else one that has what it needs from the view. Fields that can stay empty wait to be chosen. */
function firstActive(form: FeatureForm, values: Values): string | null {
  const refs = shownFields(form, values).filter((f): f is FormField & { type: "refs" } => f.type === "refs" && (f.many ? f.min > 0 : isRequired(form, values, f.key)));
  const short = (f: FormField & { type: "refs" }): boolean => refsOf(values[f.key]).length < f.min;
  return (refs.find(short) ?? refs.find((f) => f.takes.some((k) => PICKABLE.has(k))))?.key ?? null;
}

export type ShapeAfter = (doc: PartDoc, after: string | null) => Promise<PartShape>;
export type Broken = (out: schema.PartEditOut, doc: PartDoc | null, but?: string | null) => string[];

/** Runs a write after those before it. `why` says of its answer why it did not save, or null. */
export type InTurn = <T>(run: () => Promise<T>, why: (out: T) => string | null, onPage?: boolean) => Promise<T>;
/** One `part.edit` of the part as `on` was read. */
export type Send = (on: PartDoc, ops: readonly Record<string, unknown>[], more: Partial<schema.PartEditIn>) => Promise<schema.PartEditOut>;
export interface Writing {
  read: () => Promise<void>;
  wrote: (part: string, out: schema.PartEditOut) => void;
  /** The part is as this window last wrote it. */
  isOwn: (doc: PartDoc) => boolean;
  inTurn: InTurn;
  send: Send;
}

export function createPartFeatures(ctx: SliceCtx, { read, wrote, isOwn, inTurn, send, told: problemOf }: Writing & { told: (written: boolean) => string | null }): PartFeatures & { rebuilt(): void; park(): void; shapeAfter: ShapeAfter; broken: Broken } {
  const slice = (): PartsSlice => ctx.get().parts;
  const units = () => ctx.get().ui.units;
  const forms = new Map<string, Promise<FeatureForm>>();
  let asked: unknown = null;

  const formOf = (kind: string): Promise<FeatureForm> => {
    const { client, projectId } = ctx.conn();
    // Another session may know other kinds.
    if (asked !== client) forms.clear();
    asked = client;
    let form = forms.get(kind);
    if (form === undefined) {
      form = client.call("part.help", { projectId, topic: kind }).then((h) => featureForm(kind, h.schema, h.example));
      forms.set(kind, form);
      form.catch(() => forms.delete(kind));
    }
    return form;
  };

  const dry = (part: string, list: readonly Record<string, unknown>[]): Promise<schema.PartEditOut> => {
    const { client, projectId } = ctx.conn();
    return client.call("part.edit", { projectId, part, ops: ops(list), dry_run: true, allow_errors: true });
  };

  const ownShape = (doc: PartDoc, after: string | null): PartShape => ({ after, revision: doc.revision, meshes: doc.meshes ?? [], bodies: doc.numbers?.bodies ?? 0 });

  /** The part as it stood after the feature `after`: `""` before the first, null for the whole. */
  const shapeAfter = async (doc: PartDoc, after: string | null): Promise<PartShape> => {
    const later = suppressed(doc.features.slice(barIndex(doc.features, after) + 1));
    if (later.length === 0) return ownShape(doc, after);
    const out = await dry(doc.part, later);
    if (out.refused != null) throw new Error(out.refused.messages.join(" "));
    return { after, revision: doc.revision, meshes: out.meshes ?? [], bodies: out.numbers?.bodies ?? 0 };
  };

  // ---- the rollback bar ------------------------------------------------------------

  let rolls = 0;
  /** The features of each part as last read, in order. */
  const orders = new Map<string, string[]>();
  const roll = async (): Promise<void> => {
    const { doc, bar } = slice();
    const n = ++rolls;
    if (doc === null || bar === null) {
      ctx.patch("parts", { rolled: null, rolling: false });
      return;
    }
    ctx.patch("parts", { rolling: true });
    try {
      const rolled = await shapeAfter(doc, bar);
      if (n === rolls) ctx.patch("parts", { rolled, rolling: false });
    } catch (e) {
      if (n === rolls) ctx.patch("parts", { rolled: null, rolling: false, bar: null, problem: { title: "The part could not be rolled back", messages: [message(e)], hint: null } });
    }
  };

  // ---- the dialog ------------------------------------------------------------------

  /** Which dialog is open; an answer meant for another is dropped. */
  let opened = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let trying = false;
  let again = false;

  const patchDialog = (partial: Partial<FeatureDialog>): void => ctx.patch("parts", (p) => (p.dialog === null ? {} : { dialog: { ...p.dialog, ...partial } }));
  /** The dialog, where it can be changed: not while it is written. */
  const free = (): FeatureDialog | null => {
    const d = slice().dialog;
    return d?.saving === true ? null : d;
  };
  /** Changes the one that is being written wherever it is by now: on screen, or left open on its part. Null takes it away. */
  const onWritten = (part: string, partial: Partial<FeatureDialog> | null): void =>
    ctx.patch("parts", (p) => {
      if (p.dialog?.part === part && p.dialog.saving === true) return { dialog: partial === null ? null : { ...p.dialog, ...partial } };
      const { [part]: left, ...rest } = p.drafts;
      if (left?.dialog.saving !== true) return {};
      return { drafts: partial === null ? rest : { ...rest, [part]: { ...left, dialog: { ...left.dialog, ...partial } } } };
    });

  /** A parameter of the part can be typed by its name alone. */
  const spelt = (fields: Readonly<Record<string, unknown>>, doc: PartDoc): Record<string, unknown> => {
    const names = doc.params.map((p) => p.name);
    return Object.fromEntries(Object.entries(fields).map(([key, v]) => [key, typeof v === "string" ? withParams(v, names) : v]));
  };
  const opOf = (d: FeatureDialog, doc: PartDoc): Record<string, unknown> => {
    const fields = spelt(writtenFields(d.form, d.values, units()), doc);
    if (d.feature !== null) return { op: "change_feature", feature: d.feature, set: { ...fields, ...clearedFields(d.form, d.values, d.was) } };
    return { op: "add_feature", name: d.name, ...placeAtBar(doc.features, slice().bar), feature: { kind: d.kind, ...fields } };
  };

  /** What the session says of the dialog's feature: by field where it names one, and of the whole. */
  const said = (d: FeatureDialog, doc: PartDoc, out: schema.PartEditOut): Pick<FeatureDialog, "said" | "wrong"> => {
    const wrong: Record<string, string> = {};
    const own = new Set(d.form.fields.map((f) => f.key));
    const about = { fields: writtenFields(d.form, d.values, units()), title: (key: string) => d.form.fields.find((f) => f.key === key)?.title ?? words(key) };
    if (out.refused != null && out.refused.reason !== "feature_errors") {
      const text = refusalText(out.refused, doc);
      const field = out.refused.messages.map((m) => /^([a-z_]+)(?:[/[].*)?: (.+)$/s.exec(m)).find((m) => m !== null && own.has(m[1]!));
      if (field != null) {
        wrong[field[1]!] = [sentence(field[2]!), text.hint].filter((x) => x !== null).join(" ");
        return { said: null, wrong };
      }
      return { said: { text: text.messages.join(" "), fix: null, lost: [] }, wrong };
    }
    // A feature that comes out as it is saved is not among the changes.
    const mine = out.features?.find((f) => (d.feature === null ? f.change === "added" : f.id === d.feature)) ?? doc.features.find((f) => f.id === d.feature);
    if (mine?.status !== "failed") return { said: null, wrong };
    for (const p of out.problems ?? []) {
      const field = new RegExp(`^/features/${mine.id}/(\\w+)`).exec(p.path ?? "")?.[1];
      if (field !== undefined && own.has(field)) wrong[field] ??= [sentence(p.message), p.hint == null || p.hint === "" ? "" : sentence(p.hint)].join(" ").trim();
    }
    if (Object.keys(wrong).length > 0) return { said: null, wrong };
    return { said: { message: mine.message ?? null, hint: mine.hint ?? null, ...explain(mine, about, doc), lost: mine.lost ?? [] }, wrong };
  };

  const attempt = async (): Promise<void> => {
    if (trying) {
      again = true;
      return;
    }
    const n = opened;
    trying = true;
    try {
      do {
        again = false;
        const { dialog: d, doc } = slice();
        if (d === null || doc === null || d.part !== doc.part || d.stale) return;
        const missing = formProblems(d.form, d.values, units());
        if (Object.keys(missing).length > 0) {
          patchDialog({ result: null, would: null, asking: false, said: null, wrong: {} });
          return;
        }
        const at = d.feature === null ? barIndex(doc.features, slice().bar) : doc.features.findIndex((f) => f.id === d.feature);
        const off = doc.features[at]?.status === "suppressed" && d.feature !== null ? [{ op: "suppress_feature", feature: d.feature, suppressed: false }] : [];
        const later = suppressed(doc.features.slice(at + 1));
        const out = await dry(doc.part, [opOf(d, doc), ...off, ...later]);
        if (n !== opened) return;
        if (again) continue;
        const says = said(d, doc, out);
        const made = out.features?.find((f) => (d.feature === null ? f.change === "added" : f.id === d.feature))?.id ?? d.feature;
        const failed = says.said !== null || Object.keys(says.wrong).length > 0;
        const shape = (o: schema.PartEditOut): PartShape => ({ after: d.base?.after ?? null, revision: doc.revision, meshes: o.meshes ?? [], bodies: o.numbers?.bodies ?? 0 });
        const fix = says.said?.fix ?? null;
        // What would build at one size stays on show while another that does not is typed.
        const kept = d.would !== null && d.would.field === fix?.field && fixText(d.would) === fixText(fix) && d.would.revision === doc.revision ? d.would : null;
        patchDialog({ asking: false, ...says, made, result: failed ? null : shape(out), would: kept });
        // A failed feature leaves the part as it was before it. Where a size is known that builds, the view shows that.
        if (fix === null || kept !== null || !d.form.fields.some((f) => f.key === fix.field)) continue;
        const nearest = await dry(doc.part, [opOf({ ...d, values: { ...d.values, ...fixed(fix) } }, doc), ...off, ...later]);
        if (n !== opened) return;
        if (!again && Object.keys(said(d, doc, nearest).wrong).length === 0 && said(d, doc, nearest).said === null) patchDialog({ would: { ...shape(nearest), ...fix }, made: nearest.features?.find((f) => (d.feature === null ? f.change === "added" : f.id === d.feature))?.id ?? made });
      } while (again);
    } catch (e) {
      if (n === opened) patchDialog({ asking: false, result: null, would: null, said: { text: message(e), fix: null, lost: [] } });
    } finally {
      trying = false;
      // Another dialog opened, or was changed, while this one was being answered.
      if (again && slice().dialog !== null) void attempt();
      else if (n !== opened && slice().dialog?.asking === true) void attempt();
    }
  };

  const tryIt = (wait = TRY_AFTER_MS): void => {
    clearTimeout(timer);
    const d = slice().dialog;
    if (d === null || d.stale) return;
    patchDialog({ asking: true, refused: null });
    timer = setTimeout(() => void attempt(), wait);
  };

  const readBase = async (): Promise<void> => {
    const n = opened;
    const { dialog: d, doc, bar } = slice();
    if (d === null || doc === null) return;
    const at = d.feature === null ? barIndex(doc.features, bar) : doc.features.findIndex((f) => f.id === d.feature) - 1;
    try {
      const base = await shapeAfter(doc, doc.features[at]?.id ?? "");
      if (n === opened) patchDialog({ base });
    } catch (e) {
      if (n === opened) patchDialog({ said: { text: message(e), fix: null, lost: [] } });
    }
  };

  const open = async (kind: string, make: (form: FeatureForm, doc: PartDoc) => Pick<FeatureDialog, "feature" | "name" | "values" | "was"> | null): Promise<void> => {
    // One that is being written is on its way out, and nothing takes its place before its answer.
    if (slice().dialog?.saving === true) return;
    const n = ++opened;
    clearTimeout(timer);
    const { doc } = slice();
    if (doc === null) return;
    try {
      const form = await formOf(kind);
      if (n !== opened || slice().doc === null || slice().dialog?.saving === true) return;
      const d = make(form, doc);
      if (d === null) return;
      ctx.patch("parts", {
        problem: null,
        picks: [],
        feature: d.feature,
        dialog: { part: doc.part, kind, form, on: doc.revision, stale: false, ...d, active: firstActive(form, d.values), preview: true, base: null, result: null, would: null, made: d.feature, asking: true, said: null, wrong: {}, refused: null },
      });
      await readBase();
      if (n === opened) tryIt(0);
    } catch (e) {
      if (n === opened) ctx.patch("parts", { problem: { title: `The ${words(kind).toLowerCase()} dialog could not be opened`, messages: [message(e)], hint: null } });
    }
  };

  const close = (): void => {
    // What is being written cannot be taken back here: it is in the part, or it is refused and can be cancelled then.
    if (slice().dialog?.saving === true) return;
    opened++;
    clearTimeout(timer);
    ctx.patch("parts", (p) => ({ dialog: null, feature: p.dialog?.feature ?? p.feature }));
  };

  /** What a dialog shows of a part that is no longer the one it was tried on. */
  const UNTRIED = { base: null, result: null, would: null, asking: false, said: null, wrong: {}, refused: null } as const;

  /** Keeps the dialog for when its part is on screen again. */
  const park = (): void => {
    const { dialog: d, bar } = slice();
    if (d === null) return;
    opened++;
    clearTimeout(timer);
    ctx.patch("parts", (p) => ({ dialog: null, ...(isDraft(d, units()) ? { drafts: { ...p.drafts, [d.part]: { dialog: { ...d, ...UNTRIED }, bar } } } : {}) }));
  };

  /** The dialog on the part as it is now. What somebody else changed shows, unless the person has typed over it. */
  const follow = (d: FeatureDialog, doc: PartDoc): void => {
    opened++;
    const now = doc.features.find((f) => f.id === d.feature);
    const mine = changedFields(d.form, d.values, d.was, units());
    const was = (now?.fields ?? {}) as Values;
    patchDialog({
      on: doc.revision,
      stale: false,
      asking: true,
      refused: null,
      // The feature it changed is gone: what it holds becomes a new one.
      ...(now === undefined ? { feature: null, made: null, was: {} } : { name: now.name, was, values: { ...d.values, ...saved(d.form, was), ...Object.fromEntries(Object.keys(mine).map((key) => [key, d.values[key]])) } }),
    });
    void readBase();
    tryIt(0);
  };

  const setValues = (values: Values): void => {
    const d = free();
    if (d === null) return;
    const shown = shownFields(d.form, values);
    // A choice can take away the field that was being picked for.
    const active = shown.some((f) => f.key === d.active) ? d.active : firstActive(d.form, values);
    patchDialog({ values, active });
    tryIt();
  };

  /** Puts references into the field that takes picks, or takes them out when `toggle` finds them there. */
  const give = (refs: readonly Ref[], toggle: boolean): boolean => {
    const d = free();
    const field = d?.form.fields.find((f) => f.key === d.active);
    if (d === null || d.stale || field?.type !== "refs") return false;
    const fits = refs.filter((r) => field.takes.includes(refTarget(r).kind));
    if (fits.length === 0) return false;
    let held = [...refsOf(d.values[field.key])];
    for (const r of fits) {
      const had = held.some((h) => refKey(h) === refKey(r));
      if (had && toggle) held = held.filter((h) => refKey(h) !== refKey(r));
      else if (!had) held.push(r);
    }
    // One too many takes the place of the oldest.
    if (held.length > field.max) held = held.slice(held.length - field.max);
    setValues({ ...d.values, [field.key]: field.many ? held : (held.at(-1) ?? null) });
    return true;
  };

  // ---- changes --------------------------------------------------------------------

  /** Which features the edit would leave broken, each with its reason. */
  const broken: Broken = (out, doc, but = null) =>
    (out.features ?? []).filter((f) => f.status === "failed" && f.was !== "failed" && f.id !== but).map((f) => `${f.name}: ${explain(f as Failure, { fields: doc?.features.find((x) => x.id === f.id)?.fields ?? {} }, doc).text}`);

  const change: PartFeatures["change"] = (title, list, label, force = false) => {
    const { doc } = slice();
    return doc === null ? Promise.resolve(false) : inTurn(() => changeNow(doc, title, list, label, force), problemOf);
  };
  const changeNow = async (asked: PartDoc, title: string, list: readonly Record<string, unknown>[], label: string, force: boolean): Promise<boolean> => {
    // Of the part it was asked of, as the change before this one left that.
    const now = slice().doc;
    const doc = now?.part === asked.part ? now : asked;
    ctx.patch("parts", { busy: true, problem: null });
    try {
      const out = await send(doc, list, { label, ...(force ? { allow_errors: true } : {}) });
      if (isNotKept(out)) {
        ctx.patch("parts", { problem: { title, ...NOT_KEPT } });
        await read();
        return false;
      }
      if (!out.applied) {
        const would = broken(out, doc);
        const only = out.refused?.reason === "feature_errors";
        const text = refusalText(out.refused ?? { messages: [out.summary] }, doc);
        ctx.patch("parts", {
          problem: only && would.length > 0 ? { title, messages: [`It would leave ${would.length === 1 ? "a feature" : `${would.length} features`} broken.`, ...would], hint: null, force: { title, ops: list, label, part: doc.part } } : { title, messages: text.messages, hint: text.hint },
        });
        return false;
      }
      wrote(doc.part, out);
      await read();
      return true;
    } catch (e) {
      ctx.patch("parts", { problem: { title, ...callFailure(e) } });
      if (isConflict(e)) await read();
      return false;
    } finally {
      ctx.patch("parts", { busy: false });
    }
  };

  /** Writes what the dialog held when it was accepted. By the time of the answer it can be left open on its part, with another on screen. */
  const acceptNow = async (d: FeatureDialog, doc: PartDoc, force: boolean): Promise<boolean> => {
    try {
      const set = d.feature === null ? opOf(d, doc) : { op: "change_feature", feature: d.feature, set: spelt(changedFields(d.form, d.values, d.was, units()), doc) };
      const out = await send(doc, [set], { label: `${d.feature === null ? "Add" : "Change"} ${d.name}`, ...(force ? { allow_errors: true } : {}) });
      if (isNotKept(out)) {
        // What the dialog holds stays, to be made again on the part as it is by then.
        ctx.patch("parts", { problem: { title: `${d.name} was not saved`, ...NOT_KEPT } });
        await read();
        return false;
      }
      if (!out.applied) {
        const would = broken(out, doc, d.feature ?? out.features?.find((f) => f.change === "added")?.id ?? null);
        onWritten(d.part, { asking: false, ...said(d, doc, out), refused: { would, force: out.refused?.reason === "feature_errors" } });
        return false;
      }
      const made = d.feature ?? out.features?.find((f) => f.change === "added")?.id ?? null;
      if (slice().dialog?.saving === true) {
        opened++;
        // The bar goes to just after what was added at it.
        ctx.patch("parts", (p) => ({ dialog: null, feature: made, ...(p.bar !== null && d.feature === null && made !== null ? { bar: made, rolled: d.result ?? p.rolled } : {}) }));
      } else onWritten(d.part, null);
      wrote(d.part, out);
      await read();
      return true;
    } catch (e) {
      onWritten(d.part, { asking: false, said: { text: failureText(e), fix: null, lost: [] } });
      // The dialog then meets the part as it is now, and is out of date.
      if (isConflict(e)) await read();
      return false;
    } finally {
      ctx.patch("parts", { busy: false });
      onWritten(d.part, { saving: false });
      // It was not written, and the part became another while it was tried, or the dialog was left and came back.
      const now = slice();
      if (now.dialog !== null && now.doc?.part === now.dialog.part && (now.doc.revision !== now.dialog.on || now.dialog.base === null)) meet(now.doc);
    }
  };
  /** What was last said of drafts, and to whom. */
  let told: { client: unknown; sub: string | null; parts: string } | null = null;

  /** The part has another revision than the dialog's, or the dialog came back to it. */
  const meet = (doc: PartDoc): void => {
    const d = slice().dialog;
    // While it is written the answer says whether a change that is seen was this one.
    if (d === null || d.saving === true) return;
    const there = d.feature === null || doc.features.some((f) => f.id === d.feature);
    // A change the person makes beside the dialog is no news to them.
    if (d.on === doc.revision || slice().busy || isOwn(doc) || !isDraft(d, units())) {
      if (there) follow(d, doc);
      else close();
    } else if (!d.stale) {
      opened++;
      clearTimeout(timer);
      patchDialog({ ...UNTRIED, stale: true });
    }
  };

  const nameOf = (id: string): string => slice().doc?.features.find((f) => f.id === id)?.name ?? id;

  return {
    ...EMPTY_FEATURES,
    shapeAfter,
    broken,
    async readKinds(): Promise<void> {
      if (slice().kinds !== null) return;
      try {
        const { client, projectId } = ctx.conn();
        const { kinds } = await client.call("part.help", { projectId });
        ctx.patch("parts", { kinds: kinds ?? [] });
      } catch {
        // The tools stay as they are: none can open a dialog without the session.
      }
    },
    rollTo(after): void {
      const { doc, dialog, sketch } = slice();
      if (doc === null || dialog !== null || sketch !== null) return;
      const bar = after !== null && barIndex(doc.features, after) === doc.features.length - 1 && after !== "" ? null : after;
      if (bar === slice().bar) return;
      ctx.patch("parts", { bar, picks: [] });
      void roll();
    },
    rebuilt(): void {
      const { doc } = slice();
      if (doc === null) return;
      const left = slice().dialog === null ? slice().drafts[doc.part] : undefined;
      if (left !== undefined) ctx.patch("parts", ({ drafts: { [doc.part]: _, ...drafts } }) => ({ drafts, dialog: left.dialog, bar: left.bar, feature: left.dialog.feature }));
      else if (slice().dialog !== null && slice().dialog!.part !== doc.part) park();
      const { bar } = slice();
      const ids = new Set(doc.features.map((f) => f.id));
      // The feature the bar stood after is gone: the nearest before it that is left takes its place.
      const order = orders.get(doc.part) ?? [];
      if (bar !== null && bar !== "" && !ids.has(bar)) ctx.patch("parts", { bar: order.slice(0, Math.max(0, order.indexOf(bar))).findLast((id) => ids.has(id)) ?? "" });
      orders.set(doc.part, [...ids]);
      void roll();
      meet(doc);
    },
    park,
    reapplyDialog(): void {
      const { doc } = slice();
      const d = free();
      if (d === null || doc === null || !d.stale || d.part !== doc.part || beyondReach(d, doc)) return;
      follow(d, doc);
    },
    async tellDrafts(): Promise<void> {
      if (ctx.client === null || ctx.projectId === null) return;
      const { client, projectId } = ctx.conn();
      const parts = draftedParts(slice(), units());
      // The app server forgets them with the window's subscription.
      const sub = ctx.get().project.subscriptionId;
      if (told?.client !== client || told.sub !== sub) told = { client, sub, parts: "" };
      if (told.parts === parts.join()) return;
      const mine = told;
      const before = mine.parts;
      mine.parts = parts.join();
      try {
        await client.call("part.draft", { projectId, parts });
      } catch {
        // Said again with the next change.
        if (mine.parts === parts.join()) mine.parts = before;
      }
    },
    editFeature(id): Promise<void> {
      const f = slice().doc?.features.find((x) => x.id === id);
      if (f === undefined) return Promise.resolve();
      return open(f.kind, (form, doc) => {
        const now = doc.features.find((x) => x.id === id);
        if (now === undefined) return null;
        const was = (now.fields ?? {}) as Values;
        return { feature: id, name: now.name, was, values: { ...newValues(form, null, {}), ...saved(form, was) } };
      });
    },
    newFeature(kind, picks = slice().picks, chosen = slice().feature): Promise<void> {
      return open(kind, (form, doc) => {
        const beyond = cannotSay(form);
        if (beyond.length > 0) {
          ctx.patch("parts", { problem: { title: `A ${form.title.toLowerCase()} cannot be made in a dialog`, messages: [`It needs what a dialog has no way to ask for: ${beyond.join(", ").toLowerCase()}.`], hint: "Ask the agent to add it." } });
          return null;
        }
        const above = doc.features.slice(0, barIndex(doc.features, slice().bar) + 1);
        const last = above.findLast((f) => f.kind === kind);
        const from = above.find((f) => f.id === chosen);
        const given: Record<string, unknown> = {};
        let left: Ref[] = picks.flatMap((t) => (t.name === "" ? [] : [{ [t.kind]: t.name }]));
        if (from !== undefined) left.push({ feature: from.id }, ...(OF_KIND[from.kind] === undefined ? [] : [{ [OF_KIND[from.kind]!]: from.id }]));
        for (const f of form.fields) {
          if (f.type === "refs") {
            // A choice that hides the field, or a field that can be left empty, does not get what was picked for another.
            if (f.many ? f.min === 0 : !form.required.includes(f.key) && !form.rules.some((r) => r.requires.includes(f.key))) continue;
            const fits = left.filter((r) => f.takes.includes(refTarget(r).kind)).slice(0, f.max);
            if (fits.length === 0) continue;
            given[f.key] = f.many ? fits : fits[0];
            left = left.filter((r) => !fits.includes(r));
          } else if (f.type === "profiles") {
            // The last sketch nothing is made from yet, whether as an outline or for its points.
            const uses = above.filter((x) => x.kind !== "sketch").map((x) => JSON.stringify(x.fields ?? {}));
            const sketches = above.filter((x) => x.kind === "sketch");
            const sketch = from?.kind === "sketch" ? from : (sketches.findLast((x) => !uses.some((u) => u.includes(`"${x.id}"`) || u.includes(`"${x.id}/`))) ?? sketches.at(-1));
            if (sketch !== undefined) given[f.key] = { sketch: sketch.id, pick: f.choices[0]?.value ?? "material" };
          } else if (f.type === "choice" && f.initial === "new_body" && f.choices.some((c) => c.value === "add") && above.some((x) => x.status === "ok" && x.fields?.["operation"] !== undefined)) given[f.key] = "add";
        }
        let values = newValues(form, (last?.fields ?? null) as Values | null, given);
        // What was picked says how the feature is made: a plane on a face, not beside one.
        for (const r of form.rules) {
          const w = r.when.length === 1 ? r.when[0]! : null;
          if (w === null || !r.requires.some((k) => given[k] !== undefined) || w.is.includes(values[w.key])) continue;
          if (shownFields(form, values).some((f) => f.type === "refs" && given[f.key] !== undefined)) continue;
          values = { ...values, [w.key]: w.is[0] };
        }
        return { feature: null, name: freeName(doc.features, form.title), was: {}, values };
      });
    },
    setField(key, value): void {
      slice().setFields({ [key]: value });
    },
    setFields(values): void {
      const d = free();
      if (d !== null) setValues({ ...d.values, ...values });
    },
    setActive(key): void {
      if (free() !== null) patchDialog({ active: key });
    },
    setPreview(on): void {
      patchDialog({ preview: on });
    },
    giveRefs: give,
    giveTopo(what: readonly Topo[], toggle): boolean {
      return give(
        what.flatMap((t) => (t.name === "" ? [] : [{ [t.kind]: t.name }])),
        toggle,
      );
    },
    giveFeature(id): boolean {
      const { doc } = slice();
      const d = free();
      const f = doc?.features.find((x) => x.id === id);
      if (d === null || f === undefined || id === d.feature) return false;
      if (give([{ feature: id }], true)) return true;
      const own = OF_KIND[f.kind];
      if (own !== undefined && give([{ [own]: id }], true)) return true;
      const profiles = d.form.fields.find((x) => x.type === "profiles");
      if (f.kind !== "sketch" || profiles === undefined) return false;
      setValues({ ...d.values, [profiles.key]: { sketch: id, pick: "material" } });
      return true;
    },
    async acceptDialog(force = false): Promise<boolean> {
      const { dialog: d, doc, busy } = slice();
      if (d === null || doc === null || busy || d.stale) return false;
      const missing = formProblems(d.form, d.values, units());
      if (Object.keys(missing).length > 0) {
        patchDialog({ pressed: true });
        return false;
      }
      if (!isDraft(d, units())) {
        close();
        return true;
      }
      clearTimeout(timer);
      ctx.patch("parts", { busy: true });
      patchDialog({ saving: true, asking: false });
      return inTurn(() => acceptNow(d, doc, force), (written) => (written ? null : `${d.name} was not saved.`));
    },
    closeDialog: close,
    change,
    changeAnyway(): Promise<boolean> {
      const { doc, problem } = slice();
      const force = problem?.force;
      return force === undefined || doc?.part !== force.part ? Promise.resolve(false) : change(force.title, force.ops, force.label, true);
    },
    moveFeature(id, after): Promise<boolean> {
      const { doc, bar } = slice();
      const features = doc?.features ?? [];
      const at = features.findIndex((f) => f.id === id);
      const rest = features.filter((f) => f.id !== id);
      if (at === -1 || rest.length === 0 || (features[at - 1]?.id ?? "") === after || id === after) return Promise.resolve(true);
      // The bar stands after the feature that was before it, not wherever the moved one goes.
      if (bar === id) ctx.patch("parts", { bar: features[at - 1]?.id ?? "" });
      const place = after === "" ? { before: rest[0]!.id } : { after };
      // A move that breaks something is still what was asked for: the list then marks what broke.
      return change("The feature was not moved", [{ op: "move_feature", feature: id, ...place }], `Move ${nameOf(id)}`, true);
    },
    suppressFeature(id, off): Promise<boolean> {
      return change(`The feature was not switched ${off ? "off" : "on"}`, [{ op: "suppress_feature", feature: id, suppressed: off }], `${off ? "Suppress" : "Unsuppress"} ${nameOf(id)}`, true);
    },
    renameFeature(id, name): Promise<boolean> {
      const to = name.trim();
      if (to === "" || to === nameOf(id)) return Promise.resolve(true);
      return change("The feature was not renamed", [{ op: "rename_feature", feature: id, name: to }], `Rename ${nameOf(id)} to ${to}`);
    },
    deleteFeature(id): Promise<boolean> {
      return change(`${nameOf(id)} was not deleted`, [{ op: "delete_feature", feature: id }], `Delete ${nameOf(id)}`);
    },
    setLook(on, color): Promise<boolean> {
      return change("The appearance was not changed", [{ op: "set_appearance", on: on.map((t) => ({ [t.kind]: t.name })), ...(color === null ? {} : { look: { color } }) }], color === null ? "Clear color" : "Set color");
    },
  };
}
