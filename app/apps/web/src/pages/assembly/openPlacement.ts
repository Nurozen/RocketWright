import { componentRef, type AppStore, type Placing } from "../../state/index.ts";

const key = (p: Placing): string => ("id" in p ? `c/${p.id}` : `part/${p.document}`);

/**
 * Opens the Placement panel, on the page it is on. One that is open on another
 * part and was changed is the person's to accept or give up first, as it is
 * before the page is left.
 */
export async function openPlacement(store: AppStore, placing: Placing): Promise<void> {
  const ui = () => store.getState().ui;
  const open = ui().placing;
  if (ui().page === "assembly" && open !== null && key(open) === key(placing)) return;
  // A page change closes the panel, so it opens after that, and not at all when the person stayed.
  if (ui().page !== "assembly") await ui().goToPage("assembly");
  if (ui().page !== "assembly") return;
  await ui().place(placing);
  const { selection } = store.getState();
  if (ui().placing === placing && "id" in placing && !selection.refs.includes(componentRef(placing.id))) selection.select([componentRef(placing.id)], "tree");
}
