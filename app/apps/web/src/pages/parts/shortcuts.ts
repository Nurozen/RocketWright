/** The Parts page's shortcuts: the sheet lists them all, and a test holds the page to the list. None works while a field has the focus. */
export interface Shortcut {
  keys: string;
  what: string;
}

/** The tools a key opens, by kind of feature. */
export const TOOL_KEYS: Readonly<Record<string, string>> = { sketch: "Shift+S", extrude: "Shift+E", revolve: "Shift+W", fillet: "Shift+F" };

export const SHORTCUTS: readonly { group: string; keys: readonly Shortcut[] }[] = [
  {
    group: "Make",
    keys: [
      { keys: "Shift+S", what: "Sketch, on what is picked" },
      { keys: "Shift+E", what: "Extrude" },
      { keys: "Shift+W", what: "Revolve" },
      { keys: "Shift+F", what: "Fillet" },
      { keys: "Enter", what: "Accept what the dialog holds" },
      { keys: "Escape", what: "Cancel the dialog" },
    ],
  },
  {
    group: "Draw, in a sketch",
    keys: [
      { keys: "L", what: "Line" },
      { keys: "R", what: "Rectangle" },
      { keys: "C", what: "Circle" },
      { keys: "A", what: "Arc" },
      { keys: "S", what: "Spline; Enter or a double click ends it" },
      { keys: "P", what: "Project what is there of the part or the rocket" },
      { keys: "D", what: "Dimension" },
      { keys: "T", what: "Trim" },
      { keys: "Q", what: "Guide lines: turn what is picked, or what comes next, to construction" },
      { keys: "Arrows", what: "Move the drawing point, with the view focused; Alt moves it finely" },
      { keys: "Enter", what: "Click where the drawing point is" },
      { keys: "G", what: "Take hold of what the drawing point is on, to move it with the arrows; G again lets go" },
      { keys: "Shift", what: "Hold to draw without snapping" },
      { keys: "Tab", what: "Go to the sizes of what was just drawn" },
      { keys: "Delete", what: "Delete what is picked" },
      { keys: "Arrows", what: "Move a size's number, with it focused; Enter changes it" },
      { keys: "Ctrl+Enter", what: "Confirm the sketch" },
      { keys: "Escape", what: "Put down the tool, then cancel the sketch" },
    ],
  },
  {
    group: "Pick",
    keys: [
      { keys: "Click", what: "Pick, or let go" },
      { keys: "B", what: "Select with a box; or hold Shift and drag" },
      { keys: "O", what: "Go to what lies behind; Shift+O goes back" },
      { keys: "Space", what: "Clear the selection" },
      { keys: "Arrows", what: "Step through faces and edges, with the view focused" },
      { keys: "Enter", what: "Pick what the arrows stepped to" },
      { keys: "Shift+F10", what: "Open the menu of what is there" },
    ],
  },
  {
    group: "Look",
    keys: [
      { keys: "F", what: "Fit the part in the view" },
      { keys: "+ -", what: "Look closer, or from further away" },
      { keys: "Shift+Arrows", what: "Turn the view, with the view focused" },
      { keys: "Alt+Shift+Arrows", what: "Slide the view" },
      { keys: "N", what: "Look straight at the picked face, or at the open sketch" },
      { keys: "M", what: "Measure" },
      { keys: "?", what: "This list" },
    ],
  },
  {
    group: "Feature list",
    keys: [
      { keys: "Enter", what: "Open the chosen feature" },
      { keys: "F2", what: "Rename it" },
      { keys: "Alt+↑ ↓", what: "Move it up or down" },
      { keys: "Delete", what: "Delete it" },
      { keys: "↑ ↓", what: "Move the rollback bar, when it is chosen" },
    ],
  },
];
