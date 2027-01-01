/**
 * What this app styles inside its agent pane. The embed takes its colours and
 * fonts from the host's theme and nothing else, and its row of a tool call
 * cuts the tool's name and what it did to one line of the pane's 380 px
 * ("Measure custom p… · One body, no wa…"). Here the two are one text that
 * wraps, with the space between them that the row's own gap gave. Electron-free;
 * `main.ts` puts it into each document the pane loads. The hooks are Lecturn's own
 * test ids; one that is gone leaves its row as Lecturn draws it.
 *
 * Lecturn rests a thread at its end. In a low window its composer and the room
 * it keeps under each message for buttons that only a pointer shows take a
 * third of the pane, and the request the last answer is to is above its top.
 * There the composer's rows close up, and the buttons stand in the message's
 * own margin. The pages' mockups are in a high window, which keeps Lecturn's.
 */
const ROW = '[data-testid="app-tool-row"]';
const LABEL = '[data-testid="app-tool-row-label"]';
/** What holds a row's icon, name, summary and state, in that order. */
const ITEMS = `span:has(> ${LABEL})`;
const SUMMARY = '[data-testid="app-tool-row-summary"]';

const BUBBLE = "[data-chat-user-message-bubble]";
/** What holds a message: the person's, and the agent's. */
const ASKED = `[data-timeline-row-kind="message"]:has(${BUBBLE})`;
const SAID = `[data-timeline-row-kind="message"]:not(:has(${BUBBLE}))`;
const FOOTER = '[data-testid="embed-composer-footer"]';

/** The pane of a window under 940 px, in which the agent's pane is under 780. */
const LOW = `
@media (max-height: 780px) {
  [data-chat-composer-body] {
    padding-top: 10px !important;
  }
  ${FOOTER}[data-embed-composer-footer-stacked] {
    gap: 0;
    min-height: 0;
    padding-top: 0 !important;
    padding-bottom: 8px !important;
  }
  ${ASKED} > div {
    position: relative;
  }
  ${ASKED} ${BUBBLE} + div {
    position: absolute;
    right: 0;
    bottom: -16px;
  }
  ${SAID} {
    padding-bottom: 0;
  }
  ${SAID} [data-thread-find-text] + div {
    margin-top: 0;
  }
}
`;

export const PANE_STYLE = `
${ROW} div:has(> span > ${LABEL}) {
  white-space: normal;
}
${ROW} ${ITEMS} {
  display: block;
  position: relative;
  padding-inline: 22px;
}
${ROW} ${ITEMS} > :first-child > *,
${ROW} ${ITEMS} > svg {
  position: absolute;
  top: 4px;
  left: 0;
}
${ROW} ${ITEMS} > svg {
  right: 0;
  left: auto;
}
${ROW} ${LABEL} *,
${ROW} ${SUMMARY} {
  display: inline;
  overflow: visible;
  white-space: normal;
  overflow-wrap: anywhere;
}
${ROW} ${SUMMARY}::before {
  content: " ";
}
${LOW}`;

/** The slice of Electron's `WebContents` this uses. */
export interface StyledContents {
  on(event: "dom-ready", listener: () => void): unknown;
  insertCSS(css: string): Promise<string>;
}

/** Styles every document `contents` loads from now on: a style that is put in goes with its document. */
export function stylePane(contents: StyledContents): void {
  // A document that has gone by then has nothing to style.
  contents.on("dom-ready", () => void contents.insertCSS(PANE_STYLE).catch(() => undefined));
}
