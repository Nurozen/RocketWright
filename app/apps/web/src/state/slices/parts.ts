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
import { copyName, duplicateOps, sameIds } from "../../pages/parts/duplicate.ts";
import { partIdFor } from "../../pages/parts/model.ts";
import { topoKey } from "../../viewport/topo.ts";
import { trackWrite } from "../dirtyFields.ts";
import { noteLanded } from "../mutate.ts";
import type { PartsSlice, SliceCtx } from "../types.ts";
import { createPartFeatures, EMPTY_FEATURES } from "./partFeatures.ts";

/** What disconnecting goes back to. */
export const EMPTY_PARTS = { list: null, listError: null, open: null, doc: null, docError: null, feature: null, picks: [], makers: null, busy: false, problem: null, ...EMPTY_FEATURES } as const;

/** What goes with the part that was open. */
const OTHER_PART = { feature: null, picks: [], bar: null, rolled: null, rolling: false, dialog: null } as const;

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function createPartsSlice(ctx: SliceCtx): PartsSlice {
  // A newer read makes an older answer worthless, whichever arrives last.
  let reads = 0;

  const slice = () => ctx.get().parts;

  /** The part to show: the one that is open, else the first. */
  const openIn = (list: readonly schema.PartEntry[], wanted: string | null): string | null => (list.some((p) => p.id === wanted) ? wanted : (list[0]?.id ?? null));

  const read = async (open?: string): Promise<void> => {
    if (ctx.client === null || ctx.projectId === null) return;
    const { client, projectId } = ctx.conn();
    const n = ++reads;
    // Nor does an answer from a project that was closed meanwhile.
    const mine = (): boolean => n === reads && ctx.client === client;
    let list: schema.PartEntry[];
    try {
      ({ parts: list } = await client.call("part.list", { projectId }));
    } catch (e) {
      if (mine()) ctx.patch("parts", { listError: message(e) });
      return;
    }
    if (!mine()) return;
    const id = openIn(list, open ?? slice().open);
    // The name and the tabs show at once; the document follows.
    ctx.patch("parts", (p) => ({ list, listError: null, open: id, ...(id === p.open ? {} : OTHER_PART), ...(id === p.doc?.part ? {} : { doc: null, docError: null }) }));
    if (id === null) return;
    try {
      const doc = await client.call("part.get", { projectId, part: id });
      if (!mine()) return;
      const was = slice().doc;
      ctx.patch("parts", (p) => ({ doc, docError: null, feature: doc.features.some((f) => f.id === p.feature) ? p.feature : null }));
      if (was?.part !== doc.part || was.revision !== doc.revision || was.state !== doc.state) rebuilt();
      void readMakers(doc);
    } catch (e) {
      // A document that cannot be read has no features to show; the list says what is wrong with it.
      if (mine()) ctx.patch("parts", { doc: null, docError: message(e) });
    }
  };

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
      if (!out.applied) {
        ctx.patch("parts", { problem: { title, messages: out.refused?.messages ?? [out.summary], hint: out.refused?.hint ?? null } });
        return false;
      }
      noteLanded(ctx, out.model_hash);
      await read(open);
      return true;
    } catch (e) {
      ctx.patch("parts", { problem: { title, messages: [message(e)], hint: null } });
      return false;
    } finally {
      ctx.patch("parts", { busy: false });
    }
  };

  const { rebuilt, ...features } = createPartFeatures(ctx, () => read());
  const names = (): string[] => (slice().list ?? []).map((p) => p.name);
  const ids = (): string[] => (slice().list ?? []).map((p) => p.id);
  const nameOf = (id: string): string => slice().list?.find((p) => p.id === id)?.name ?? id;

  return {
    ...EMPTY_PARTS,
    ...features,
    refresh: () => read(),
    show(id): void {
      if (slice().open === id) return;
      ctx.patch("parts", { open: id, doc: null, docError: null, ...OTHER_PART });
      void read(id);
    },
    selectFeature(id): void {
      if (slice().dialog !== null) {
        if (id !== null) features.giveFeature(id);
        return;
      }
      ctx.patch("parts", { feature: id, picks: [] });
    },
    pick(what): void {
      if (slice().dialog !== null) {
        features.giveTopo([what], true);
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
      ctx.patch("parts", (p) => ({ picks: what, feature: what.length > 0 ? null : p.feature }));
    },
    clearSelection(): void {
      // What a dialog holds goes one by one, from its own list.
      if (slice().dialog !== null) return;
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
      return edit("The part was not deleted", { part: id, ops: [{ op: "delete_part" }], label: `Delete part ${nameOf(id)}` }, next);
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
    setParam(id, name, value): Promise<string | null> {
      const { client, projectId } = ctx.conn();
      ctx.patch("parts", { busy: true });
      const write = client
        .call("part.edit", { projectId, part: id, ops: [{ op: "set_param", name, value }], label: `Set ${name} to ${value}` })
        .then(async (out) => {
          if (!out.applied) return out.refused?.messages.join(" ") ?? out.summary;
          noteLanded(ctx, out.model_hash);
          await read();
          return null;
        }, message)
        .finally(() => ctx.patch("parts", { busy: false }));
      return trackWrite(write, (why) => why);
    },
  };
}
