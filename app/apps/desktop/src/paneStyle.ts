/**
 * What this app styles inside its agent pane. The embed takes its colours and
 * fonts from the host's theme and nothing else, and its row of a tool call
 * cuts the tool's name and what it did to one line of the pane's 380 px
 * ("Measure custom p… · One body, no wa…"). Here the two are one text that
 * wraps, with the space between them that the row's own gap gave. Electron-free;
 * `main.ts` puts it into each document the pane loads. The hooks are Lecturn's own
 * test ids; one that is gone leaves its row as Lecturn draws it.
 */
const ROW = '[data-testid="app-tool-row"]';
const LABEL = '[data-testid="app-tool-row-label"]';
/** What holds a row's icon, name, summary and state, in that order. */
const ITEMS = `span:has(> ${LABEL})`;
const SUMMARY = '[data-testid="app-tool-row-summary"]';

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
`;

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
