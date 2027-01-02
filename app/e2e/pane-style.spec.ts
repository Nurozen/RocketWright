/**
 * What the desktop app's own style (`apps/desktop/src/paneStyle.ts`) does to a
 * chat in a low window: the composer is lower, a message keeps no empty row
 * under it, and the row's buttons stay on it, off its words. On Lecturn's
 * markup at the pin, with the sizes its utility classes give; the captures of
 * `s-parts-studio` and `s-parts-agent` have the real one.
 */
import { expect, test } from "@playwright/test";
import { PANE_STYLE } from "../apps/desktop/src/paneStyle.ts";

const SIZES = `
@layer utilities {
  body { margin: 0; font: 14px/23px sans-serif; }
  .row { contain: paint; } .pb { padding-bottom: 16px; }
  .ask { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; }
  .bubble { max-width: 80%; padding: 12px; } .acts { height: 28px; } .acts.said { margin-top: 6px; }
  .body { padding: 24px 12px 8px; height: 23px; }
  .foot { display: flex; flex-direction: column; gap: 4px; min-height: 92px; box-sizing: border-box; padding: 26px 12px 10px; } .foot > div { height: 28px; }
}`;
const CHAT = `
<div class="row"><div class="pb" id="asked" data-timeline-row-kind="message"><div class="ask"><div class="bubble" data-chat-user-message-bubble="true"><p id="words" style="margin:0">Add slots for a strap.</p></div><div class="acts" id="tools">copy</div></div></div></div>
<div class="row"><div class="pb" id="said" data-timeline-row-kind="message"><div><div data-thread-find-text="true">There is a slot beside each wall.</div><div class="acts said">copy</div></div></div></div>
<div id="composer"><div class="body" data-chat-composer-body="true"></div><div class="foot" data-testid="embed-composer-footer" data-embed-composer-footer-stacked="true"><div></div><div></div></div></div>`;

test("in a low window the chat gives its empty rows to the exchange, and in a high one it is Lecturn's", async ({ page }) => {
  const sizes = async (height: number, style: string) => {
    await page.setViewportSize({ width: 381, height });
    await page.setContent(`<style>${SIZES}</style><style>${style}</style>${CHAT}`);
    return page.evaluate(() => {
      const box = (id: string) => document.getElementById(id)!.getBoundingClientRect();
      const [asked, tools, words] = [box("asked"), box("tools"), box("words")];
      return { asked: asked.height, said: box("said").height, composer: box("composer").height, toolsIn: tools.bottom <= asked.bottom && tools.top >= words.bottom };
    });
  };
  const lecturn = await sizes(865, "");
  expect(await sizes(865, PANE_STYLE)).toEqual(lecturn);
  const low = await sizes(641, PANE_STYLE);
  expect(low).toMatchObject({ asked: lecturn.asked - 32, said: lecturn.said - 22, toolsIn: true });
  expect(low.composer).toBeLessThanOrEqual(lecturn.composer - 35);
});
