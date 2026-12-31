/**
 * What a clear part shows behind it is a copy of the picture so far, kept by
 * three for each target it draws into. Those copies share one size: drawing a
 * clear part small (a thumbnail) makes the view behind it throw away and remake
 * its own full-size copy at its next draw, while the clear parts it does not
 * refresh still hold the old one. The graphics card then refuses the whole
 * frame, and the view stays at the last one it drew. So each copy here gets a
 * size of its own.
 */
import * as THREE from "three/webgpu";

type Copies = { getTextureForReference(reference?: unknown): THREE.Texture };

let done = false;

/** Before the first clear part is drawn anywhere in the page. */
export function ownGlassTargets(): void {
  if (done) return;
  done = true;
  const nodes = THREE.ViewportTextureNode.prototype as unknown as Copies;
  const own = new WeakSet<THREE.Texture>();
  const get = nodes.getTextureForReference;
  nodes.getTextureForReference = function (this: Copies, reference: unknown = null): THREE.Texture {
    const copy = get.call(this, reference);
    if (reference !== null && !own.has(copy)) {
      own.add(copy);
      const { width, height } = copy.image as { width: number; height: number };
      copy.source = new THREE.TextureSource({ width, height });
    }
    return copy;
  };
}
