// @vitest-environment jsdom
/** The faces an open placement has: read anew when a reading of them failed. */
import { act, useEffect } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderInto, unmountAll } from "../../testing/render.tsx";
import type { FaceSet } from "../../viewport/componentFaces.ts";
import type { Component } from "./placement.ts";
import { AGAIN_MS, useFaces, type Faces } from "./useFaces.ts";

const TUBE = [{ id: "tube", cut: false, shape: { type: "body_tube" } }] as unknown as Component[];
const set = { faces: [], mesh: {}, measured: [] } as unknown as FaceSet;
let faces: Faces;

function Probe({ source, hash = "h1", ready = true }: { source: Parameters<typeof useFaces>[0]; hash?: string; ready?: boolean }) {
  const now = useFaces(source, hash, TUBE, "tube", false, undefined, ready);
  useEffect(() => void (faces = now), [now]);
  return null;
}
const point = () => act(async () => faces.want("tube"));

afterEach(async () => {
  vi.useRealTimers();
  await unmountAll();
});

describe("the faces of what a placement is on", () => {
  it("come after a failure once the pointer is on it again, without asking at every move of it", async () => {
    vi.useFakeTimers({ toFake: ["performance"] });
    let answer: FaceSet | null = null;
    const read = vi.fn<() => Promise<FaceSet | null>>(async () => answer);
    await renderInto(<Probe source={{ read }} />);
    expect(read).toHaveBeenCalledTimes(1);
    answer = set;
    await point();
    await point();
    expect(read).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(AGAIN_MS);
    await point();
    expect(read).toHaveBeenCalledTimes(2);
    expect(faces.known.get("tube")).toBe(set);
  });

  it("come by themselves when the engine is back", async () => {
    let answer: FaceSet | null = null;
    const source = { read: async () => answer };
    const root = await renderInto(<Probe source={source} ready={false} />);
    answer = set;
    await act(async () => root.render(<Probe source={source} />));
    expect(faces.known.get("tube")).toBe(set);
  });

  it("are not those of the rocket before", async () => {
    let done: (s: FaceSet) => void = () => undefined;
    const source = { read: (_c: string, hash: string) => (hash === "h1" ? new Promise<FaceSet>((r) => (done = r)) : Promise.resolve(set)) };
    const root = await renderInto(<Probe source={source} />);
    await act(async () => root.render(<Probe source={source} hash="h2" />));
    await act(async () => done({ ...set }));
    expect(faces.known.get("tube")).toBe(set);
  });
});
