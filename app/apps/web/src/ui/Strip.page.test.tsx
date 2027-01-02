// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderInto, unmountAll } from "../testing/render.tsx";
import { Strip } from "./Strip.tsx";

afterEach(async () => {
  await unmountAll();
  vi.restoreAllMocks();
});

/** A strip whose labels are 100 wide, in a bar that gives it 97 alone and 102 with its arrows: what shrinks beside it shrinks more then. */
function lay(): void {
  const scrolls = (el: Element): boolean => el.closest("[data-scrolls]") !== null;
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
    if (this.classList.contains("rw-strip")) return scrolls(this) ? 102 : 97;
    return this.tagName === "NAV" ? (scrolls(this) ? 54 : 97) : 200;
  });
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(100);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const i = Number(this.dataset["i"] ?? 0);
    return { left: 50 * i, right: 50 * i + 50 } as DOMRect;
  });
}

describe("a strip at the width where its arrows make room for what they are there for", () => {
  it("keeps them, and does not take them away and put them back for ever", async () => {
    lay();
    await renderInto(
      <Strip current="[data-on]" on={[]} names={["Earlier", "Later"]}>
        {(row) => (
          <nav ref={row}>
            <span data-i="0">One</span>
            <span data-i="1" data-on>
              Two
            </span>
          </nav>
        )}
      </Strip>,
    );
    expect(document.querySelectorAll(".rw-strip__arrow")).toHaveLength(2);
    expect([...document.querySelectorAll<HTMLElement>("nav span")].map((s) => s.dataset["cut"])).toEqual(["true", undefined]);
  });
});
