/**
 * The Files view's table (R7.4, mockups 07 and 09; under the 3D preview, 08):
 * one row per file that will be written, or per solid of a file holding
 * several, with the component, file name, size, volume and status. Every
 * value is the `ExportOut`'s (`model.ts` `fileRows`); the table only draws.
 *
 * Each row's thumbnail is the solid the file holds (`rowThumbs.ts`, from
 * `export.preview`): one fin, not the fin set. Until that picture lands, or
 * when it cannot be made, the row shows the model's part thumbnail.
 */
import { useMemo } from "react";
import { iconFor } from "../assembly/ComponentTree.tsx";
import { PartThumb } from "../../render/PartThumb.tsx";
import { thumbKey } from "../../render/thumbnails.ts";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { selectedComponentIds } from "../../state/slices/selection.ts";
import { DataTable, type DataColumn } from "../../ui/DataTable.tsx";
import { STATUS_LABEL, type ComponentIndex, type FileRow } from "./model.ts";
import { NO_THUMBS, type RowThumbs } from "./rowThumbs.ts";

export interface FilesTableProps {
  store: AppStore;
  rows: readonly FileRow[];
  index: ComponentIndex;
  /** `ready` before writing, `written` after. */
  state: "ready" | "written";
  /** One merged solid: the first column names a solid, not a component. */
  merged: boolean;
  dense?: boolean | undefined;
  /** Pictures of the exported solids, by solid name. */
  solidThumbs?: RowThumbs | undefined;
}

/** The thumbnail box (px): the rendered solid fills it; the model thumbnail keeps its aspect inside it. */
const THUMB_W = 48;
const THUMB_H = 44;

function StatusCell({ status }: { status: FileRow["status"] }) {
  const warn = status === "loose" || status === "approximated";
  const tone = status === "error" ? "danger" : warn ? "warning" : "success";
  return (
    <span className="rw-fab-status" data-tone={tone}>
      <Icon name={status === "error" ? "error-circle" : warn ? "alert" : "check-circle"} size={18} />
      {STATUS_LABEL[status]}
    </span>
  );
}

/** The table's columns: the component (thumbnail and name), file, size, volume and status. Their widths fit the contents (`fabricate.css`). */
function filesColumns(merged: boolean, index: ComponentIndex, thumbs: Readonly<Record<string, string>>, solids: Readonly<Record<string, string>>): DataColumn<FileRow>[] {
  return [
    {
      key: "component",
      label: merged ? "Solid" : "Component",
      render: (r) => {
        const c = index.get(r.componentId);
        const solid = r.solid === null ? undefined : solids[r.solid];
        return (
          <span className="rw-fab-files__part" title={r.label}>
            {solid !== undefined ? (
              <span className="rw-part-thumb rw-fab-files__thumb" data-testid="fabricate.files.thumb" data-source="solid" style={{ width: THUMB_W, height: THUMB_H }} aria-hidden>
                <img src={solid} alt="" draggable={false} />
              </span>
            ) : (
              (c !== undefined || r.part !== null) && <PartThumb url={merged || c === undefined ? undefined : thumbs[thumbKey(r.componentId)]} icon={c === undefined ? "part" : iconFor(c)} size={THUMB_H} width={THUMB_W} testId="fabricate.files.thumb" className="rw-fab-files__thumb" />
            )}
            <span className="rw-fab-files__name">{r.label}</span>
          </span>
        );
      },
    },
    { key: "file", label: "File", render: (r) => <span title={r.file}>{r.file}</span> },
    { key: "size", label: "Size (mm)", numeric: true, render: (r) => r.size ?? "—" },
    { key: "volume", label: "Volume (mm³)", numeric: true, render: (r) => r.volume ?? "—" },
    { key: "status", label: "Status", render: (r) => <StatusCell status={r.status} /> },
  ];
}

export function FilesTable({ store, rows, index, state, merged, dense, solidThumbs = NO_THUMBS }: FilesTableProps) {
  const thumbs = useAppState(store, (s) => s.thumbs.urls);
  const refs = useAppState(store, (s) => s.selection.refs);
  const selected = useMemo(() => new Set(selectedComponentIds(refs)), [refs]);
  const columns = filesColumns(merged, index, thumbs, solidThumbs.urls);
  return (
    <DataTable
      label={state === "written" ? "Files written" : "Files to write"}
      className="rw-fab-files"
      dense={dense}
      columns={columns}
      rows={rows}
      rowKey={(r) => r.key}
      attrs={{
        "data-testid": "fabricate.files",
        "data-state": state,
        "data-count": rows.length,
        "data-thumbs": solidThumbs.state,
        "data-preview-ms": solidThumbs.previewMs ?? undefined,
        "data-preview-bytes": solidThumbs.previewBytes ?? undefined,
        "data-preview-triangles": solidThumbs.triangles ?? undefined,
        "data-thumbs-ms": solidThumbs.renderMs ?? undefined,
      }}
      rowAttrs={(r) => ({
        "data-testid": "fabricate.files.row",
        "data-component": r.componentId,
        "data-part": r.part ?? undefined,
        "data-file": r.file,
        "data-bytes": r.bytes,
        "data-status": r.status,
        "data-selected": selected.has(r.componentId) ? "true" : undefined,
      })}
    />
  );
}
