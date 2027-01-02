/**
 * What the session says of files when something is written, in a person's
 * words: a file that somebody has open elsewhere and that has mistakes in it,
 * one that another program saved in the same moment, and the copies that are
 * kept of what was replaced. Its own sentences name tools and commits.
 */
import type { schema } from "@rw/contracts";
import { RpcCallError } from "./rpc.ts";

export interface Said {
  messages: string[];
  hint: string | null;
}

/** Mistakes named of a file that cannot be read. */
const MISTAKES = 3;

/** Somebody else changed the part since it was read here, so an edit of what was read is not written. */
export const isConflict = (e: unknown): boolean => e instanceof RpcCallError && e.api?.code === "conflict" && / was changed since that revision/.test(e.message);

/** Why a call failed. */
export function callFailure(e: unknown): Said {
  const text = e instanceof Error ? e.message : String(e);
  if (!(e instanceof RpcCallError) || e.api == null) return { messages: [text], hint: null };
  const errors = /^`?(\S+?)`? has errors, so (.+?)(?:; nothing is written)?\.?$/.exec(text);
  if (e.api.code === "invalid_input" && errors !== null) {
    const found = e.api.diagnostics ?? [];
    const of = found.slice(0, MISTAKES).map((d) => `${d.line == null ? "" : `Line ${d.line}: `}${d.message.replace(/\.?$/, ".")}`);
    return { messages: [`\`${errors[1]!}\` has errors, so ${errors[2]!}.`, ...of], hint: "Mend the file where it was changed, or go back to an earlier step of the design history." };
  }
  const unbuilt = e.api.diagnostics?.find((d) => d.code === "RW-E160");
  if (unbuilt !== undefined) {
    const why = /^the part `[^`]+` comes out without (.+)$/.exec(unbuilt.message);
    return {
      messages: why === null ? [text] : [`${text.replace(/, as it comes out without .+$/, "").replace(/^t/, "T")}: it comes out without ${why[1]!.replace(/\.?$/, ".")}`],
      hint: "Open the part to mend or delete what does not build, or suppress it if the part is meant to be without it.",
    };
  }
  if (isConflict(e)) return { messages: ["Somebody else changed the part in the same moment, so nothing was written."], hint: NOT_KEPT.hint };
  const held = /^(`\S+`) was changed on disk and is not read yet, because (.+) has errors; nothing is written\.?$/.exec(text);
  if (e.api.code === "conflict" && held !== null) return { messages: [`${held[1]!} was changed on disk and is not read yet, because ${held[2]!} has errors. Nothing was written.`], hint: `Mend ${held[2]!} first.` };
  return { messages: [text], hint: e.api.code === "conflict" ? "Look at what is there now, and try again." : null };
}

/** The same in one line. */
export const failureText = (e: unknown): string => {
  const { messages, hint } = callFailure(e);
  return [...messages, ...(hint === null ? [] : [hint])].join(" ");
};

/** An edit that was neither refused nor written: the file is as another program saved it in the same moment. */
export const isNotKept = (out: Pick<schema.PartEditOut, "applied" | "refused">): boolean => !out.applied && out.refused == null;
export const NOT_KEPT: Said = {
  messages: ["Another program saved the part's file in the same moment. The file is as that program wrote it, and this change is not in it."],
  hint: "Look at the part as it is now, and make the change again.",
};

/** The warnings of a write that tell of a file that was replaced, or left as another program wrote it. */
export function fileNotes(warnings: readonly string[] | undefined): string[] {
  return (warnings ?? []).filter((w) => /is left as that program wrote it|is kept in `/.test(w)).map(inWords);
}

/** All a restore has to say. */
export const restoreNotes = (warnings: readonly string[] | undefined): string[] => (warnings ?? []).map(inWords);

function inWords(warning: string): string {
  const met = /^(\S+) was changed by another program during a commit and is left as that program wrote it \((.+)\); the committed text is in the history$/.exec(warning);
  if (met !== null) return `\`${met[1]!}\` was saved by another program in the same moment and is left as that program wrote it: ${met[2]!}. The change made here is in the design history.`;
  if (warning.startsWith("no file is changed")) return "No file changed: that version differs only in what the engine works out by itself.";
  const kept = /^`?([^\s`]+)`? (had errors|was changed by hand|is replaced)(.*)$/.exec(warning);
  const text = kept === null ? warning : `\`${kept[1]!}\` ${kept[2]!}${kept[3]!}`;
  return `${text.charAt(0).toUpperCase()}${text.slice(1).replace(/\.?$/, ".")}`;
}
