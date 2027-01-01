/**
 * `parts`: the project's custom parts for the Parts page, read and changed
 * through the session's own tools. The page never writes a file: each action
 * here is one `part.edit`, so it is one step of the design history and Undo
 * takes it back like any other.
 *
 * What is drawn stays out of the store: `doc` names the meshes, and the view
 * fetches them.
 */
import type { schema } from "@rw/contracts";
import { agentSteps, noticed, newProblems, sizesSince, stepKey, stepsOn, type Seen } from "../../pages/parts/coedit.ts";
import { copyName, duplicateOps, sameIds } from "../../pages/parts/duplicate.ts";
import { bodiesOf, partIdFor, type PartDoc } from "../../pages/parts/model.ts";
import { topoKey } from "../../viewport/topo.ts";
import { trackWrite } from "../dirtyFields.ts";
import { noteLanded } from "../mutate.ts";
import type { PartsSlice, SliceCtx } from "../types.ts";
import { callFailure, failureText, isNotKept, NOT_KEPT } from "../writeWords.ts";
import { createPartFeatures, EMPTY_FEATURES } from "./partFeatures.ts";
import { createPartSketch, EMPTY_SKETCHING } from "./partSketch.ts";

/** What disconnecting goes back to. */
export const EMPTY_PARTS = { list: null, bodies: [], listError: null, open: null, doc: null, docError: null, feature: null, picks: [], makers: null, busy: false, problem: null, seen: {}, sizes: {}, ...EMPTY_FEATURES, ...EMPTY_SKETCHING } as const;

/**
 * The list says of a part that it is as `doc` has it, so the document need not
 * be read again. One whose meshes were not at hand is: they may be now.
 */
export function isAsRead(doc: PartDoc, p: schema.PartEntry): boolean {
  const drawn = doc.state !== "current" || (doc.meshes ?? []).length > 0 || bodiesOf(doc) === 0;
  return p.revision != null && p.id === doc.part && p.revision === doc.revision && p.state === doc.state && p.upgrade?.result === doc.upgrade?.result && drawn;
}

/** What goes with the part that was open. */
const OTHER_PART = { cancelled: null, feature: null, picks: [], bar: null, rolled: null, rolling: false } as const;

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function createPartsSlice(ctx: SliceCtx): PartsSlice {
  // A newer read makes an older answer worthless, whichever arrives last.
  let reads = 0;

  const slice = () => ctx.get().parts;

  /** The part to show: the one that is open, else the first. */
  const openIn = (list: readonly schema.PartEntry[], wanted: string | null): string | null => (list.some((p) => p.id === wanted) ? wanted : (list[0]?.id ?? null));

  const readList = async (): Promise<void> => {
    if (ctx.client === null || ctx.projectId === null) return;
    const { client, projectId } = ctx.conn();
    const n = ++reads;
    const mine = (): boolean => n === reads && ctx.client === client;
    try {
      const { parts: list, bodies = [] } = await client.call("part.list", { projectId });
      if (mine()) ctx.patch("parts", { list, bodies, listError: null });
    } catch (e) {
      if (mine()) ctx.patch("parts", { listError: message(e) });
    }
  };

  /** The part to open once the list has it. A read for this can be overtaken by one for news, which then does it. */
  let next: string | null = null;
  const read = async (open?: string): Promise<void> => {
    if (ctx.client === null || ctx.projectId === null) return;
    if (open !== undefined) next = open;
    const { client, projectId } = ctx.conn();
    const n = ++reads;
    // Nor does an answer from a project that was closed meanwhile.
    const mine = (): boolean => n === reads && ctx.client === client;
    let list: schema.PartEntry[];
    let bodies: schema.PartBodyFile[];
    try {
      ({ parts: list, bodies = [] } = await client.call("part.list", { projectId }));
    } catch (e) {
      if (mine()) ctx.patch("parts", { listError: message(e) });
      return;
    }
    if (!mine()) return;
    const id = openIn(list, next ?? slice().open);
    next = null;
    if (id !== slice().open) park();
    // The name and the tabs show at once; the document follows.
    ctx.patch("parts", (p) => ({ list, bodies, listError: null, open: id, ...(id === p.open ? {} : OTHER_PART), ...(id === p.doc?.part ? {} : { doc: null, docError: null }) }));
    if (id === null) return;
    const asOf = headOf();
    try {
      const was = slice().doc;
      const same = was !== null && isAsRead(was, list.find((p) => p.id === id)!);
      const doc = same ? (was as schema.PartGetOut) : await client.call("part.get", { projectId, part: id });
      if (!mine()) return;
      ctx.patch("parts", (p) => ({ doc, docError: null, feature: doc.features.some((f) => f.id === p.feature) ? p.feature : null }));
      if (asOf === headOf()) watch(doc);
      if (was?.part !== doc.part || was.revision !== doc.revision || was.state !== doc.state) rebuilt();
      void readMakers(doc);
    } catch (e) {
      // A document that cannot be read has no features to show; the list says what is wrong with it.
      if (mine()) ctx.patch("parts", { doc: null, docError: message(e) });
    }
  };

  // ---- who did what ----------------------------------------------------------------

  const history = () => ctx.get().project.snapshot?.history ?? null;
  const headOf = (): number | null => history()?.steps.reduce((n, s) => Math.max(n, s.seq), 0) ?? null;

  /** Each part as it was last read, with the history of that moment. */
  let lastRead: { client: unknown; of: Map<string, Seen> } = { client: null, of: new Map() };
  /** A step whose part is still being built, and the part as it was before it. */
  let unmeasured: { step: string; before: PartDoc } | null = null;

  /** Works out what an agent's step did to the part, where the session does not say (`coedit.ts`). */
  const watch = (doc: PartDoc): void => {
    const now = history();
    const seq = headOf();
    if (now === null || seq === null) return;
    if (lastRead.client !== ctx.client) lastRead = { client: ctx.client, of: new Map() };
    const was = lastRead.of.get(doc.part);
    if (was !== undefined) {
      // The step of a change that was just made is not in the history yet.
      if (was.doc.revision !== doc.revision && !stepsOn(now, doc.part).some((s) => s.seq > was.seq)) return;
      const sized = sizesSince(was, doc, now);
      if (sized !== null) ctx.patch("parts", (p) => ({ sizes: { ...p.sizes, [stepKey(sized.step)]: sized.sizes } }));
      const found = noticed(was, doc, now, slice().seen);
      if (found !== null) {
        const step = stepKey(found.step);
        unmeasured = { step, before: was.doc };
        ctx.patch("parts", (p) => ({ seen: { ...p.seen, [step]: found.record } }));
      }
    }
    lastRead.of.set(doc.part, { doc, seq });
    if (unmeasured === null || unmeasured.before.part !== doc.part) return;
    const { step, before } = unmeasured;
    const newest = agentSteps(now, doc.part, slice().seen)[0];
    if (newest?.newest !== true || stepKey(newest.step.seq) !== step) unmeasured = null;
    else if (doc.state === "current" && doc.numbers != null) {
      unmeasured = null;
      ctx.patch("parts", (p) => ({ seen: { ...p.seen, [step]: { ...p.seen[step]!, numbers: doc.numbers!, problems: newProblems(before, doc) } } }));
    }
  };

  /** A change of the page's own was written. */
  const wrote = (part: string, out: schema.PartEditOut): void => {
    noteLanded(ctx, out);
    if (out.revision != null) written.set(part, out.revision);
    if (out.step == null) return;
    const features = (out.features ?? []).map(({ id, name, change }) => ({ id, name, change }));
    ctx.patch("parts", (p) => ({ seen: { ...p.seen, [out.step!]: { part, features, numbers: out.numbers ?? null } } }));
  };

  /** What this window last made of each part. It is read only later, when something else may be open on the part, and is no news to that. */
  const written = new Map<string, string>();
  const isOwn = (doc: PartDoc): boolean => written.get(doc.part) === doc.revision;

  /**
   * Which feature made each face. The mesh names the feature a face was drawn
   * by; for a pattern's copy that is the feature it copies, so the session is
   * asked. Without an answer the page goes by the labels.
   */
  const readMakers = async (doc: schema.PartGetOut): Promise<void> => {
    const { part, revision } = doc;
    if (doc.state !== "current" || (doc.meshes ?? []).length === 0) return;
    if (slice().makers?.part === part && slice().makers?.revision === revision) return;
    try {
      const { client, projectId } = ctx.conn();
      const of: Record<string, string> = {};
      for (let offset: number | null | undefined = 0; offset != null; ) {
        const page: schema.PartNamesOut = await client.call("part.names", { projectId, part, kind: "face", offset, limit: 1000 });
        if (ctx.client !== client || page.revision !== revision) return;
        for (const n of page.names) if (n.feature != null) of[n.name] = n.feature;
        offset = page.next_offset;
      }
      if (slice().doc?.part === part && slice().doc?.revision === revision) ctx.patch("parts", { makers: { part, revision, of } });
    } catch {
      // The labels still say most of it.
    }
  };

  /** One edit. True when it was written; otherwise `problem` says why not. */
  const edit = async (title: string, args: Omit<schema.PartEditIn, "confirm_delete">, open?: string): Promise<boolean> => {
    const { client, projectId } = ctx.conn();
    ctx.patch("parts", { busy: true, problem: null });
    try {
      const out = await client.call("part.edit", { projectId, ...args });
      if (isNotKept(out)) {
        ctx.patch("parts", { problem: { title, ...NOT_KEPT } });
        await read();
        return false;
      }
      if (!out.applied) {
        ctx.patch("parts", { problem: { title, messages: out.refused?.messages ?? [out.summary], hint: out.refused?.hint ?? null } });
        return false;
      }
      wrote(args.part, out);
      await read(open);
      return true;
    } catch (e) {
      ctx.patch("parts", { problem: { title, ...callFailure(e) } });
      return false;
    } finally {
      ctx.patch("parts", { busy: false });
    }
  };

  const { rebuilt: featuresRebuilt, park: parkDialog, shapeAfter, broken, ...features } = createPartFeatures(ctx, () => read(), wrote, isOwn);
  const { sketchRebuilt, parkSketch, ...sketching } = createPartSketch(ctx, { read: () => read(), wrote, isOwn, shapeAfter, broken });
  const rebuilt = (): void => {
    featuresRebuilt();
    sketchRebuilt();
  };
  const park = (): void => {
    parkDialog();
    parkSketch();
  };
  /** Null once written, else why not. */
  const writeParam = (part: string, op: schema.PartOp, label: string): Promise<string | null> => {
    const { client, projectId } = ctx.conn();
    ctx.patch("parts", { busy: true });
    const write = client
      .call("part.edit", { projectId, part, ops: [op], label })
      .then(async (out) => {
        if (isNotKept(out)) {
          await read();
          return NOT_KEPT.messages[0]!;
        }
        if (!out.applied) return out.refused?.messages.join(" ") ?? out.summary;
        wrote(part, out);
        await read();
        return null;
      }, failureText)
      .finally(() => ctx.patch("parts", { busy: false }));
    return trackWrite(write, (why) => why);
  };
  const names = (): string[] => (slice().list ?? []).map((p) => p.name);
  const ids = (): string[] => (slice().list ?? []).map((p) => p.id);
  const nameOf = (id: string): string => slice().list?.find((p) => p.id === id)?.name ?? id;

  return {
    ...EMPTY_PARTS,
    ...features,
    ...sketching,
    editFeature(id): Promise<void> {
      if (slice().doc?.features.find((f) => f.id === id)?.kind !== "sketch") return features.editFeature(id);
      sketching.editSketch(id);
      return Promise.resolve();
    },
    editPlane: (id) => features.editFeature(id),
    refresh: () => read(),
    readList,
    show(id): void {
      if (slice().open === id) return;
      park();
      ctx.patch("parts", { open: id, doc: null, docError: null, ...OTHER_PART });
      void read(id);
    },
    selectFeature(id): void {
      if (slice().dialog !== null) {
        if (id !== null) features.giveFeature(id);
        return;
      }
      if (slice().sketch !== null) {
        if (slice().sketch!.fields === null) sketching.pickPlane(id);
        return;
      }
      ctx.patch("parts", { feature: id, picks: [] });
    },
    pick(what): void {
      if (slice().dialog !== null) {
        features.giveTopo([what], true);
        return;
      }
      if (slice().sketch !== null) {
        // The view says whether it is flat, and gives it to the sketch.
        if (slice().sketch!.fields === null) ctx.patch("parts", { picks: [what] });
        return;
      }
      const key = topoKey(what);
      const { picks } = slice();
      const left = picks.filter((p) => topoKey(p) !== key);
      ctx.patch("parts", { picks: left.length < picks.length ? left : [...picks, what], feature: null });
    },
    setPicks(what): void {
      if (slice().dialog !== null) {
        features.giveTopo(what, false);
        return;
      }
      if (slice().sketch !== null) return;
      ctx.patch("parts", (p) => ({ picks: what, feature: what.length > 0 ? null : p.feature }));
    },
    clearSelection(): void {
      // What a dialog holds goes one by one, from its own list.
      if (slice().dialog !== null || slice().sketch !== null) return;
      ctx.patch("parts", { picks: [], feature: null });
    },
    async measure(id, what) {
      try {
        const { client, projectId } = ctx.conn();
        return await client.call("part.measure", { projectId, part: id, ...what });
      } catch (e) {
        return { error: message(e) };
      }
    },
    dismissProblem(): void {
      ctx.patch("parts", { problem: null });
    },
    create(name): Promise<boolean> {
      const id = partIdFor(name, ids());
      return edit("The part was not made", { part: id, ops: [{ op: "create_part", name: name.trim() }], label: `New part ${name.trim()}` }, id);
    },
    rename(id, name): Promise<boolean> {
      if (name.trim() === nameOf(id)) return Promise.resolve(true);
      return edit("The part was not renamed", { part: id, ops: [{ op: "describe_part", name: name.trim() }], label: `Rename ${nameOf(id)} to ${name.trim()}` });
    },
    remove(id): Promise<boolean> {
      // The part beside it opens, as closing a tab does.
      const all = ids();
      const at = all.indexOf(id);
      const next = slice().open === id ? (all[at + 1] ?? all[at - 1]) : undefined;
      // What was begun on it goes with it.
      const drop = (gone: boolean): boolean => {
        if (gone) ctx.patch("parts", ({ drafts: { [id]: _, ...drafts }, sketches: { [id]: __, ...sketches } }) => ({ drafts, sketches }));
        return gone;
      };
      return edit("The part was not deleted", { part: id, ops: [{ op: "delete_part" }], label: `Delete part ${nameOf(id)}` }, next).then(drop);
    },
    async remakeMeshes(id): Promise<void> {
      const { client, projectId } = ctx.conn();
      await client.call("part.get", { projectId, part: id, outline: true, meshes: true });
    },
    async buildHere(id): Promise<boolean> {
      ctx.patch("parts", { problem: null });
      try {
        const { client, projectId } = ctx.conn();
        await client.call("part.get", { projectId, part: id, meshes: true });
        await read();
        return true;
      } catch (e) {
        ctx.patch("parts", { problem: { title: `${nameOf(id)} was not built`, messages: [message(e)], hint: null } });
        return false;
      }
    },
    acceptRebuilt(id): Promise<boolean> {
      return edit("The new numbers were not taken", { part: id, ops: [{ op: "accept_rebuilt" }], label: `Take the new numbers of ${nameOf(id)}` });
    },
    async importBody(path, id, replace = false) {
      try {
        const { client, projectId } = ctx.conn();
        const out = await client.call("part.importBody", { projectId, path, id, ...(replace ? { replace } : {}) });
        noteLanded(ctx, out);
        await read();
        return out;
      } catch (e) {
        return { error: message(e) };
      }
    },
    async duplicate(id): Promise<boolean> {
      const title = `${nameOf(id)} was not duplicated`;
      const refuse = (text: string): false => {
        ctx.patch("parts", { busy: false, problem: { title, messages: [text], hint: null } });
        return false;
      };
      ctx.patch("parts", { busy: true, problem: null });
      try {
        const { client, projectId } = ctx.conn();
        const doc = await client.call("part.get", { projectId, part: id });
        const name = copyName(doc.name, names());
        const part = partIdFor(name, ids());
        const copy = duplicateOps(doc, name);
        if (!copy.ok) return refuse(`This part cannot be copied: ${copy.reason}.`);
        // Tried first: a copy whose ids came out otherwise would refer to the wrong faces, and must not be written.
        const tried = await client.call("part.edit", { projectId, part, ops: copy.ops as unknown as schema.PartOp[], dry_run: true });
        // The session's hint is for whoever wrote the ops, which was this page.
        if (tried.refused != null) return refuse(`A copy could not be made the same: ${tried.refused.messages.join(" ")}.`);
        if (!sameIds(doc, (tried.ids ?? {}) as Record<string, string>)) return refuse("The copy would not refer to the same faces and edges as the original.");
        return await edit(title, { part, ops: copy.ops as unknown as schema.PartOp[], label: `Duplicate ${doc.name}` }, part);
      } catch (e) {
        return refuse(message(e));
      }
    },
    setParam: (id, name, value) => writeParam(id, { op: "set_param", name, value }, `Set ${name} to ${value}`),
    addParam: (id, name, value, kind) => writeParam(id, { op: "set_param", name, value, kind, add: true }, `Add parameter ${name}`),
    deleteParam: (id, name) => writeParam(id, { op: "delete_param", name }, `Delete parameter ${name}`),
  };
}
