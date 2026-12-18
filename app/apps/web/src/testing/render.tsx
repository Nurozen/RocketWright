/**
 * The React harness the jsdom tests share: render into a fresh host under
 * `document.body`, unmount everything after each test, and find elements by
 * `data-testid`. Importing it turns on React's act environment for that file.
 */
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let roots: Root[] = [];

/** Renders `node` into a new host element; the root, to render again. */
export async function renderInto(node: ReactNode): Promise<Root> {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => root.render(node));
  return root;
}

/** Unmounts every root `renderInto` made and empties the body (an `afterEach`). */
export async function unmountAll(): Promise<void> {
  const all = roots;
  roots = [];
  await act(async () => {
    for (const r of all) r.unmount();
  });
  document.body.replaceChildren();
}

export const byTestId = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
export const allByTestId = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
