/** The Parts page's shortcuts: the sheet lists them all, and a test holds the page to the list. None works while a field has the focus. */
export interface Shortcut {
  keys: string;
  what: string;
}

/** The tools a key opens, by kind of feature. */
export const TOOL_KEYS: Readonly<Record<string, string>> = { extrude: "Shift+E", revolve: "Shift+W", fillet: "Shift+F" };

export const SHORTCUTS: readonly { group: string; keys: readonly Shortcut[] }[] = [
  {
    group: "Make",
    keys: [
      { keys: "Shift+E", what: "Extrude" },
      { keys: "Shift+W", what: "Revolve" },
      { keys: "Shift+F", what: "Fillet" },
      { keys: "Enter", what: "Accept what the dialog holds" },
      { keys: "Escape", what: "Cancel the dialog" },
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
      { keys: "N", what: "Look straight at the picked face" },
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
