/**
 * What `FabricatePage`'s `renderPreview` draws (R7.4): the 1:1 outline for
 * DXF and SVG, the 3D preview for the solid formats. The view controls are
 * the toolbar row's (`PreviewToolbar.tsx`), shared through `ui`.
 */
import { useAppState, type AppStore } from "../../state/store.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { OutlinePreview } from "./OutlinePreview.tsx";
import { PartPreview } from "./PartPreview.tsx";
import type { PreviewUi } from "./previewUi.ts";

export function FabricatePreview({ store, client, ui }: { store: AppStore; client: RpcLike; ui: PreviewUi }) {
  const format = useAppState(store, (s) => s.fabricate.panel.format);
  return format === "dxf" || format === "svg" ? <OutlinePreview store={store} client={client} ui={ui} /> : <PartPreview store={store} client={client} ui={ui} />;
}
