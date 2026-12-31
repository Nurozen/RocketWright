import * as THREE from "three/webgpu";
import { expect, test } from "vitest";
import { ownGlassTargets } from "./glassTargets.ts";

const sized = (t: THREE.Texture) => (t.image as { width: number }).width;

test("drawing a clear part small leaves the full-size view's copy alone", () => {
  ownGlassTargets();
  const behind = new THREE.ViewportTextureNode();
  const view = behind.getTextureForReference(new THREE.RenderTarget(1200, 800));
  const thumbnail = behind.getTextureForReference(new THREE.RenderTarget(64, 64));
  (view.image as { width: number }).width = 1200;
  (thumbnail.image as { width: number }).width = 64;
  expect(sized(view)).toBe(1200);
  expect(sized(thumbnail)).toBe(64);
});

test("a target keeps its copy", () => {
  ownGlassTargets();
  const behind = new THREE.ViewportTextureNode();
  const target = new THREE.RenderTarget(1200, 800);
  const view = behind.getTextureForReference(target);
  const { source } = view;
  expect(behind.getTextureForReference(target)).toBe(view);
  expect(view.source).toBe(source);
});
