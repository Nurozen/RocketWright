/** One thing on a custom part that can be pointed at. The store holds these, so this file draws nothing in. */

export type TopoKind = "face" | "edge" | "vertex" | "body";

export interface Topo {
  kind: TopoKind;
  /** The body it is on, by its lasting name. */
  body: string;
  /** Its place in the body's mesh file; 0 for a body. */
  index: number;
  /** Its lasting name; empty when it can be seen and not referred to. */
  name: string;
}

/** The same thing in a rebuilt part has the same key, as long as it has a name. */
export function topoKey(t: Topo): string {
  return `${t.kind} ${t.body} ${t.name === "" ? `#${t.index}` : t.name}`;
}
