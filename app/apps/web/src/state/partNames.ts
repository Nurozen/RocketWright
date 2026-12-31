/**
 * A placed custom part without a name of its own goes by its document's. The
 * session gives such a component its id for a name, which is nobody's word
 * for it; the document is among the project's files.
 */
import type { ProjectSnapshot } from "@rw/contracts";

/** `sled_rail` as a person writes it, for a document that is not at hand. */
const spelled = (id: string): string => (id.charAt(0).toUpperCase() + id.slice(1)).replaceAll("_", " ");

function documentName(text: string | undefined): string | null {
  // Its name stands before the first table.
  const m = /^name\s*=\s*("(?:[^"\\]|\\.)*")/m.exec(text?.split(/^\[/m)[0] ?? "");
  if (m === null) return null;
  try {
    return JSON.parse(m[1]!) as string;
  } catch {
    return null;
  }
}

export function withPartNames<S extends Pick<ProjectSnapshot, "evaluated" | "files">>(snap: S): S {
  const nameless = (c: NonNullable<S["evaluated"]>["components"][number]): boolean => c.shape?.type === "part" && c.name === c.id;
  if (snap.evaluated == null || !(snap.evaluated.components ?? []).some(nameless)) return snap;
  const components = snap.evaluated.components.map((c) => {
    if (!nameless(c) || c.shape.type !== "part") return c;
    const { document } = c.shape;
    return { ...c, name: documentName(snap.files?.files?.[`parts/${document}.part.toml`]) ?? spelled(document) };
  });
  return { ...snap, evaluated: { ...snap.evaluated, components } };
}
