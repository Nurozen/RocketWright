/**
 * Interface glyphs the brand icon set does not cover (settings, help, menus,
 * composer). Hand-authored for RocketWright in the same style as
 * public/brand/icons: 20x20 viewBox, 1.5 px currentColor stroke, round caps.
 */
export const GLYPH_BODIES = {
  "chevron-down": '<path d="M6 8l4 4 4-4"/>',
  "chevron-right": '<path d="M8 6l4 4-4 4"/>',
  "chevron-up": '<path d="M6 12l4-4 4 4"/>',
  /** Revert (a curved arrow back). */
  undo: '<path d="M7 5L3.5 8.5 7 12"/><path d="M3.5 8.5H12a4.5 4.5 0 0 1 0 9H8"/>',
  /** Redo (the undo arrow mirrored). */
  redo: '<path d="M13 5l3.5 3.5L13 12"/><path d="M16.5 8.5H8a4.5 4.5 0 0 0 0 9h4"/>',
  /** Duplicate. */
  copy: '<rect x="7" y="7" width="9.5" height="9.5" rx="1.2"/><path d="M13 7V4.5A1 1 0 0 0 12 3.5H4.5a1 1 0 0 0-1 1V12a1 1 0 0 0 1 1H7"/>',
  /** The agent's: on what it made, and on its steps of the history. */
  agent: '<path d="M10 2.8l6.2 3.6v7.2L10 17.2l-6.2-3.6V6.4z"/><circle cx="10" cy="10" r="1.2" fill="currentColor" stroke="none"/>',
  /** What the person did by hand. */
  hand: '<path d="M6.5 10.5V5.2a1.2 1.2 0 0 1 2.4 0v4M8.9 9V3.9a1.2 1.2 0 0 1 2.4 0V9M11.3 9.2V5a1.2 1.2 0 0 1 2.4 0v7.2c0 3-1.8 5-4.4 5-2 0-3.2-.8-4.2-2.6L3 10.9c-.6-1.2 1-2.2 1.9-1.1l1.6 2"/>',
  /** The project as it was. */
  history: '<path d="M3.6 8.2A6.8 6.8 0 1 1 3.4 12"/><path d="M3.2 4.6v3.8H7"/><path d="M10 6.6V10l2.4 1.6"/>',
  /** Rename. */
  pencil: '<path d="M4 16l1-4 8.5-8.5a2 2 0 0 1 3 3L8 15z"/><path d="M12 5l3 3"/>',
  trash: '<path d="M4 5.5h12M8 5.5V3.5h4v2M5.5 5.5l1 11h7l1-11"/>',
  info: '<circle cx="10" cy="10" r="7.5"/><path d="M10 9v5M10 6.2h.01"/>',
  /** Play in a ring (Run configurations). */
  "play-circle": '<circle cx="10" cy="10" r="7.5"/><path d="M8.3 6.8l4.7 3.2-4.7 3.2z"/>',
  check: '<path d="M5 10.5l3.2 3L15 7"/>',
  "check-circle": '<circle cx="10" cy="10" r="7.5"/><path d="M6.8 10.3l2.2 2.1 4.2-4.6"/>',
  /** Filled disc with a knocked-out check: done states (teal) and the Check model button (white on teal fill). */
  "check-disc": '<circle cx="10" cy="10" r="8" fill="currentColor" stroke="none"/><path class="rw-icon__knock" d="M6.6 10.3l2.3 2.2 4.5-4.9" stroke-width="1.8"/>',
  alert: '<path d="M10 3l7.5 13h-15z"/><path d="M10 8v3.5M10 14h.01"/>',
  /** Filled severity marks of the Check model panel: the knocked-out mark takes the panel's colour. */
  "error-disc": '<circle cx="10" cy="10" r="8" fill="currentColor" stroke="none"/><path class="rw-icon__knock" d="M10 6v4.8M10 14h.01" stroke-width="1.9"/>',
  "alert-solid": '<path d="M10 3.2l7.6 13.3H2.4z" fill="currentColor" stroke-linejoin="round"/><path class="rw-icon__knock" d="M10 8.2v3.6M10 14.3h.01" stroke-width="1.8"/>',
  refresh: '<path d="M15.8 8.2A6 6 0 0 0 5 6.2L3.5 8"/><path d="M3.5 4.5V8H7"/><path d="M4.2 11.8a6 6 0 0 0 10.8 2l1.5-1.8"/><path d="M16.5 15.5V12H13"/>',
  "error-circle": '<circle cx="10" cy="10" r="7.5"/><path d="M7.5 7.5l5 5M12.5 7.5l-5 5"/>',
  spinner: '<path d="M10 2.5a7.5 7.5 0 1 1-7.5 7.5"/>',
  "status-dot": '<circle cx="10" cy="10" r="3" fill="currentColor"/>',
  "status-circle": '<circle cx="10" cy="10" r="5.5"/>',
  close: '<path d="M5.5 5.5l9 9M14.5 5.5l-9 9"/>',
  user: '<circle cx="10" cy="10" r="7.5"/><circle cx="10" cy="8.2" r="2.6"/><path d="M5.3 15.6a5.5 5.5 0 0 1 9.4 0"/>',
  stop: '<rect x="6" y="6" width="8" height="8" rx="1.2"/>',
  /** New project. */
  file: '<path d="M6 2.5h5.5l4 4V16a1.5 1.5 0 0 1-1.5 1.5H6A1.5 1.5 0 0 1 4.5 16V4A1.5 1.5 0 0 1 6 2.5z"/><path d="M11.5 2.5v4h4"/>',
  /** A closed folder (Open folder). */
  folder: '<path d="M2.5 5.5a1 1 0 0 1 1-1h4l2 2h7a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1z"/>',
  /** A rocket climbing to the right (Open sample rocket, Recent rows). */
  rocket: '<path d="M16.8 3.2c-3.6.2-6.6 1.7-8.7 4.4l-2 2.7 3.6 3.6 2.7-2c2.7-2.1 4.2-5.1 4.4-8.7z"/><circle cx="12.4" cy="7.6" r="1.2"/><path d="M6.6 9.6H3.5l2.4-2.8h2.7M10.4 13.4v3.1l2.8-2.4v-2.7M5.4 12.9l-2 3.7 3.7-2"/>',
  "folder-open": '<path d="M2.5 6V4.5h5l1.5 2h8.5V9M2.5 6v9.5h12.5l2.5-6.5H5z"/>',
  cloud: '<path d="M6.5 15.5h8a3 3 0 0 0 .4-6A4.5 4.5 0 0 0 6.3 8.6 3.5 3.5 0 0 0 6.5 15.5z"/>',
  help: '<circle cx="10" cy="10" r="7.5"/><path d="M8 8a2 2 0 1 1 2.8 1.8c-.5.3-.8.7-.8 1.3v.4"/><path d="M10 14h.01"/>',
  more: '<path d="M5 10h.01M10 10h.01M15 10h.01"/>',
  paperclip: '<path d="M14.5 9.5l-5 5a3 3 0 0 1-4.2-4.2l5.6-5.6a2 2 0 0 1 2.8 2.8L8.2 13a1 1 0 0 1-1.4-1.4L11.5 7"/>',
  plus: '<path d="M10 4v12M4 10h12"/>',
  /** Stacked runs (the agent's run comparison row). */
  layers: '<path d="M10 3l7 3.5-7 3.5-7-3.5z"/><path d="M3 10l7 3.5 7-3.5M3 13.5L10 17l7-3.5"/>',
  /** Run details (a page with lines). */
  document: '<path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15M7.5 10h5M7.5 13h5"/>',
  /** Differences between runs (bars). */
  "bar-chart": '<path d="M5 16.5V10M10 16.5V4M15 16.5v-8"/>',
  /** Trajectory analysis (a rising line over axes). */
  trend: '<path d="M3 3.5v13h14"/><path d="M5.5 13.5l3.5-4 3 2 4.5-6"/>',
  /** Stability analysis (a margin dial). */
  stability: '<circle cx="10" cy="10" r="7"/><path d="M10 3v2M10 10l3.5-3.5"/><circle cx="10" cy="10" r="1"/>',
  /** Thermal analysis (a thermometer). */
  thermometer: '<path d="M8 12.2V4.5a2 2 0 0 1 4 0v7.7a3.5 3.5 0 1 1-4 0z"/><path d="M10 8v6.5"/>',
  search: '<circle cx="9" cy="9" r="5"/><path d="M13 13l3.5 3.5"/>',
  send: '<path d="M3.5 10L16.5 4l-4 12.5-2.5-5.5z"/><path d="M10 11l6.5-7"/>',
  settings:
    '<circle cx="10" cy="10" r="2.5"/><path d="M10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4"/><circle cx="10" cy="10" r="5.5"/>',
  /** Custom parts (the Parts page): a solid block. */
  part: '<path d="M10 2.8l6.4 3.5v7.4L10 17.2l-6.4-3.5V6.3z"/><path d="M3.6 6.3L10 9.8l6.4-3.5M10 9.8v7.4"/>',
  /** A long round one, a flat one, and one that gives light. */
  "part-rod": '<path d="M4.6 6.2h10.8M4.6 13.8h10.8"/><ellipse cx="4.6" cy="10" rx="1.9" ry="3.8"/><path d="M15.4 6.2c1.05 0 1.9 1.7 1.9 3.8s-.85 3.8-1.9 3.8"/>',
  "part-plate": '<path d="M2.6 10.6l8-4.1 6.8 2.6-8 4.1z"/><path d="M2.6 10.6v2l6.8 2.6v-2M17.4 9.1v2l-8 4.1"/>',
  "part-light": '<rect x="2.8" y="10.2" width="14.4" height="4.6" rx="1"/><path d="M6.2 12.5h.01M10 12.5h.01M13.8 12.5h.01"/><path d="M10 7.4V4.4M5.6 7.6L4.2 5.2M14.4 7.6l1.4-2.4"/>',
  /** Features, by kind. */
  extrude: '<path d="M4 11.5l6-3 6 3-6 3z"/><path d="M4 11.5v2.7l6 3 6-3v-2.7"/><path d="M10 8.3V2.8M7.8 5L10 2.8 12.2 5"/>',
  revolve: '<path d="M10 2.5v15" stroke-dasharray="2.4 2"/><path d="M12.6 5.5h3.2v9h-3.2z"/><path d="M7.4 6.4c-2.4.7-4 1.9-4 3.4 0 1.9 2.6 3.3 5 3.7"/><path d="M6.6 11.6l1.9 1.9-1.9 1.9"/>',
  hole: '<path d="M3 8.2l7-3.4 7 3.4-7 3.4z"/><path d="M3 8.2v4l7 3.4 7-3.4v-4"/><ellipse cx="10" cy="8.2" rx="2.3" ry="1.1"/>',
  fillet: '<path d="M3.5 16.5v-6a7 7 0 0 1 7-7h6"/><path d="M3.5 6.5v-3h3" stroke-dasharray="1.6 1.8"/><path d="M16.5 3.5v13h-13"/>',
  chamfer: '<path d="M3.5 16.5V10l6.5-6.5h6.5v13z"/><path d="M3.5 6.5v-3h3" stroke-dasharray="1.6 1.8"/>',
  "linear-pattern": '<rect x="2.8" y="7.5" width="5" height="5" rx=".8"/><rect x="10" y="7.5" width="3.2" height="5" rx=".8"/><rect x="15" y="7.5" width="2.4" height="5" rx=".8"/>',
  "circular-pattern": '<circle cx="10" cy="4.4" r="1.9"/><circle cx="15.6" cy="10" r="1.9"/><circle cx="10" cy="15.6" r="1.9"/><circle cx="4.4" cy="10" r="1.9"/>',
  mirror: '<path d="M10 2.8v14.4" stroke-dasharray="2.4 2"/><path d="M7.4 5.5v9H3z"/><path d="M12.6 5.5v9H17z"/>',
  boolean: '<rect x="3" y="3" width="9" height="9" rx="1.2"/><rect x="8" y="8" width="9" height="9" rx="1.2"/>',
  shell: '<path d="M3.2 5.6v8.8h13.6V5.6"/><path d="M3.2 5.6h2.6v6.2h8.4V5.6h2.6"/>',
  sweep: '<path d="M4.2 16.4c0-6 3.4-9.4 9.2-9.4"/><ellipse cx="4.2" cy="16" rx="2.4" ry="1.2"/><ellipse cx="14.6" cy="7" rx="1.4" ry="3.2"/>',
  loft: '<ellipse cx="10" cy="4.6" rx="3" ry="1.3"/><rect x="3.4" y="13.2" width="13.2" height="3.6" rx=".8"/><path d="M7 4.8L3.6 13.4M13 4.8l3.4 8.4"/>',
  helix: '<path d="M4.4 5.4c0 1.5 11.2 1.5 11.2 0S4.4 6 4.4 8.4s11.2 1.8 11.2 0"/><path d="M4.4 8.4c0 3 11.2 2 11.2 3.2s-11.2 1.6-11.2 0"/><path d="M4.4 11.6c0 3 11.2 2 11.2 3.2s-11.2 1.6-11.2 0"/>',
  draft: '<path d="M3 16.5h14L13.6 4.5H6.4z"/><path d="M3 16.5v-12" stroke-dasharray="1.8 1.8"/><path d="M3 8.6c.8 0 1.6.1 2.2.4"/>',
  "variable-fillet": '<path d="M3.2 16.8c0-7.6 4.2-13.4 13.6-13.4"/><path d="M7.4 16.8c0-6.2 3.2-9.2 9.4-10.6"/><path d="M12.6 16.8c0-3.4 1.4-5.6 4.2-7"/>',
  thicken: '<path d="M3 13.4c3.4-6.6 9.4-4 14-8.4" stroke-dasharray="2.4 2"/><path d="M4.6 16c3.6-6.2 8.8-3.6 13-8M2 10.8c3.2-6 8.8-3.8 12.6-7.6"/><path d="M2 10.8L4.6 16M14.6 3.2L17.6 8"/>',
  "offset-face": '<path d="M3.2 16.6V9.4L8 6.6v7.2z"/><path d="M8.6 9.8h7.6M13.6 7.2l2.6 2.6-2.6 2.6"/><path d="M17.4 4.2v9.6" stroke-dasharray="1.8 1.8"/>',
  "screw-thread": '<path d="M6.4 2.8h7.2v14.4H6.4z"/><path d="M5 6.6l10-2M5 9.8l10-2M5 13l10-2M5 16.2l10-2"/>',
  emboss: '<path d="M2.8 13.6l5-8h9.4l-5 8z"/><path d="M2.8 13.6v2.6h9.4l5-8V5.6M12.2 13.6v2.6"/><path d="M8 11.4l1.8-3.4 1.6 3.4M8.8 10.2h2"/>',
  split: '<path d="M8 4H3.2v12H8M12 4h4.8v12H12"/><path d="M10 2.5v15" stroke-dasharray="2.4 2"/>',
  transform: '<path d="M10 2.8v14.4M2.8 10h14.4"/><path d="M8.2 4.6L10 2.8l1.8 1.8M8.2 15.4l1.8 1.8 1.8-1.8M4.6 8.2L2.8 10l1.8 1.8M15.4 8.2l1.8 1.8-1.8 1.8"/>',
  "delete-body": '<path d="M16.4 9V6.3L10 2.8 3.6 6.3v7.4L10 17.2"/><path d="M3.6 6.3L10 9.8l6.4-3.5M10 9.8v7.4M13 12.6l4 4M17 12.6l-4 4"/>',
  plane: '<path d="M2.8 13.8L6.6 5.4h10.6l-3.8 8.4z"/>',
  axis: '<path d="M3.5 16.5l13-13" stroke-dasharray="4 2 1 2"/><circle cx="10" cy="10" r="1.6"/>',
  point: '<circle cx="10" cy="10" r="2" fill="currentColor"/><path d="M10 3v3M10 14v3M3 10h3M14 10h3"/>',
  "mate-frame": '<path d="M7 13V4M7 13h9M7 13l-3.8 3.8"/><path d="M5.2 5.8L7 4l1.8 1.8M14.2 11.2L16 13l-1.8 1.8"/>',
  /** Turn a placed part the other way round. */
  flip: '<path d="M4 7h12M12.8 3.8L16 7l-3.2 3.2M16 13H4M7.2 9.8L4 13l3.2 3.2"/>',
  /** Measure a part (a ruler), and pick many things with a box. */
  measure: '<path d="M3 13.2L13.2 3l3.8 3.8L6.8 17z"/><path d="M5.6 10.6l1.6 1.6M8.2 8l2.4 2.4M10.8 5.4L12.4 7"/>',
  "box-select": '<path d="M3.5 6V3.5H6M9 3.5h2M14 3.5h2.5V6M16.5 9v2M3.5 9v2M3.5 14v2.5H6M9 16.5h2" /><path d="M12 12l5.2 1.8-2.3 1.1-1.1 2.3z"/>',
  /** The list of shortcuts, and a handle that is dragged. */
  keyboard: '<rect x="2.5" y="5" width="15" height="10" rx="1.6"/><path d="M5.5 8h.01M8.5 8h.01M11.5 8h.01M14.5 8h.01M5.5 11.8h.01M14.5 11.8h.01M8 11.8h4"/>',
  grip: '<path d="M5 8h.01M10 8h.01M15 8h.01M5 12h.01M10 12h.01M15 12h.01" stroke-width="2.2"/>',
  /** Filter a list. */
  filter: '<path d="M3.5 4.5h13L11.6 10.4v5.1l-3.2-1.7v-3.4z"/>',
  /** Fold a side panel away, and bring it back. */
  "panel-close": '<rect x="3" y="3.5" width="14" height="13" rx="1.6"/><path d="M8 3.5v13M13.6 7.7L11.3 10l2.3 2.3"/>',
  "panel-open": '<rect x="3" y="3.5" width="14" height="13" rx="1.6"/><path d="M8 3.5v13M11.4 7.7l2.3 2.3-2.3 2.3"/>',
  /** Sketch tools. */
  "sk-select": '<path d="M5.5 3.2l9.4 7.4-4.4.7-2.4 4.3z"/>',
  "sk-line": '<path d="M4.8 15.2L15.2 4.8"/><circle cx="4" cy="16" r="1.3"/><circle cx="16" cy="4" r="1.3"/>',
  "sk-rectangle": '<rect x="3" y="5" width="14" height="10"/>',
  "sk-center-rectangle": '<rect x="3" y="5" width="14" height="10"/><path d="M10 8.4v3.2M8.4 10h3.2"/>',
  "sk-circle": '<circle cx="10" cy="10" r="6.8"/><path d="M10 10h.01"/>',
  "sk-arc": '<path d="M3.6 15.4C3.6 8.9 8.9 3.6 15.4 3.6"/><circle cx="3.6" cy="16" r="1.2"/><circle cx="16" cy="3.6" r="1.2"/>',
  "sk-center-arc": '<path d="M3.6 15.4C3.6 8.9 8.9 3.6 15.4 3.6"/><path d="M15.4 13.8v3.2M13.8 15.4H17"/>',
  "sk-slot": '<rect x="2.6" y="6.4" width="14.8" height="7.2" rx="3.6"/>',
  "sk-point": '<circle cx="10" cy="10" r="2"/><path d="M10 4v2.2M10 13.8V16M4 10h2.2M13.8 10H16"/>',
  "sk-polygon": '<path d="M6.4 3.8h7.2L17.2 10l-3.6 6.2H6.4L2.8 10z"/>',
  "sk-ellipse": '<ellipse cx="10" cy="10" rx="7.4" ry="4.6"/><path d="M10 10h.01"/>',
  "sk-spline": '<path d="M3.6 14.6C6 4 9.6 6 10.4 10s4.4 5.4 6-3.6"/><circle cx="3.6" cy="15.6" r="1.2"/><circle cx="16.6" cy="5.2" r="1.2"/>',
  "sk-text": '<path d="M4.6 15.6L10 4.2l5.4 11.4M6.5 11.6h7"/>',
  "sk-project": '<path d="M3.4 6.2L10 3.2l6.6 3L10 9.2z"/><path d="M3.4 14L10 11l6.6 3L10 17z" stroke-dasharray="2.2 1.8"/>',
  "sk-import": '<path d="M5 3h6.6L15.4 6.8V17H5z"/><path d="M10.2 7.6v5.6M7.9 11l2.3 2.3 2.3-2.3"/>',
  "sk-trim": '<path d="M5.4 4l7.2 10.6M14.6 4L7.4 14.6"/><circle cx="5.8" cy="16" r="1.7"/><circle cx="14.2" cy="16" r="1.7"/>',
  "sk-extend": '<path d="M3 10h6"/><path d="M9.6 10h4" stroke-dasharray="1.6 1.6"/><path d="M12.4 7.4L15 10l-2.6 2.6M17.2 4.5v11"/>',
  "sk-split": '<path d="M3 13.5L8 11M12 9l5-2.5"/><path d="M8.4 6l3.2 8"/>',
  "sk-offset": '<rect x="3" y="6.4" width="10.4" height="10.4"/><path d="M6.6 3.2h10.2v10.2"/>',
  "sk-dimension": '<path d="M3 4.5v11M17 4.5v11M5.4 10h9.2"/><path d="M7.4 8L5.2 10l2.2 2M12.6 8l2.2 2-2.2 2"/>',
  "sk-construction": '<path d="M4 16L16 4" stroke-dasharray="2.6 2.4"/>',
  "sk-marks": '<rect x="3.4" y="3.4" width="13.2" height="13.2" rx="2.4"/><path d="M6.8 8.4h6.4M6.8 11.6h6.4"/>',
  /** Constraints: on the tools and beside the geometry. */
  "sk-coincident": '<circle cx="10" cy="10" r="4.6"/><circle cx="10" cy="10" r="1.4" fill="currentColor" stroke="none"/>',
  "sk-horizontal": '<path d="M3.4 10h13.2"/><path d="M3.4 7.6v4.8M16.6 7.6v4.8"/>',
  "sk-vertical": '<path d="M10 3.4v13.2"/><path d="M7.6 3.4h4.8M7.6 16.6h4.8"/>',
  "sk-parallel": '<path d="M5.4 16L10 4M10 16l4.6-12"/>',
  "sk-perpendicular": '<path d="M10 4v12M4 16h12"/>',
  "sk-tangent": '<circle cx="10" cy="8.6" r="4.9"/><path d="M3.6 13.8h12.8" />',
  "sk-equal": '<path d="M4.6 7.8h10.8M4.6 12.2h10.8"/>',
  "sk-midpoint": '<path d="M3 13.4h14"/><path d="M10 6l2.8 4.6H7.2z"/><path d="M3 11.6v3.6M17 11.6v3.6"/>',
  "sk-concentric": '<circle cx="10" cy="10" r="6.6"/><circle cx="10" cy="10" r="3"/>',
  "sk-symmetric": '<path d="M10 3.4v13.2" stroke-dasharray="2.4 2"/><path d="M7 5.6H4v8.8h3M13 5.6h3v8.8h-3"/>',
  "sk-collinear": '<path d="M3 15.4l5.4-4.6M11.6 8L17 3.4"/><path d="M9.4 10h.01"/>',
  "sk-fix": '<rect x="5" y="9" width="10" height="7.4" rx="1.2"/><path d="M7 9V6.6a3 3 0 0 1 6 0V9"/>',
  "sk-pierce": '<ellipse cx="10" cy="11.4" rx="6.6" ry="3.4"/><path d="M10 3v8.4M10 14.8v2.4"/>',
} as const;

export type GlyphName = keyof typeof GLYPH_BODIES;
