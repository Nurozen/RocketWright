import { describe, expect, it } from "vitest";
import { withPartNames } from "./partNames.ts";

const snap = (name: string, files: Record<string, string>) => ({ evaluated: { components: [{ id: "tube", name: "tube", shape: { type: "body_tube" } }, { id: "c7", name, shape: { type: "part", document: "sled_rail" } }] }, files: { files } }) as never as Parameters<typeof withPartNames>[0];
const names = (s: Parameters<typeof withPartNames>[0]) => withPartNames(s).evaluated!.components.map((c) => c.name);

describe("a placed part without a name", () => {
  it("goes by its document's, and one that has a name keeps it", () => {
    const files = { "parts/sled_rail.part.toml": 'name = "Rail \\"A\\""\n\n[params]\nname = "not this"\n' };
    expect(names(snap("c7", files))).toEqual(["tube", 'Rail "A"']);
    expect(names(snap("Left rail", files))).toEqual(["tube", "Left rail"]);
    expect(names(snap("c7", {}))).toEqual(["tube", "Sled rail"]);
    expect(names(snap("c7", { "parts/sled_rail.part.toml": '[params]\nname = "no"\n' }))).toEqual(["tube", "Sled rail"]);
  });
});
