/**
 * The copies of the project from before each of the agent's turns, beside the
 * design history: a list, and one press to go back to one. Going back is a
 * step of the history like any other, and Undo takes that back; but the history
 * does not hold library files, so those it replaces stay as the copy has them,
 * and the person is asked first.
 */
import type { ProjectCopy } from "@rw/contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import type { RpcLike } from "../state/rpc.ts";
import type { DeepReadonly } from "../state/index.ts";
import { stepLabel } from "./model.ts";
import { Modal } from "../ui/Modal.tsx";
import { Icon } from "./Icon.tsx";

/** What a session says that has no copies to list. Any other failure is of the moment. */
const NO_COPIES = /\bunknown (tool|method)\b/;

/** The project's copies, newest first, read again with each step and when the engine is back; none where the session keeps none. */
export function useProjectCopies(client: RpcLike | null, projectId: string | null, head: number | null, ready: boolean): { copies: readonly ProjectCopy[]; read: () => void } {
  const [copies, setCopies] = useState<readonly ProjectCopy[]>([]);
  const state = useRef<{ client: RpcLike | null; asked: number; deaf: boolean }>({ client: null, asked: 0, deaf: false });
  const read = useCallback(() => {
    const s = state.current;
    if (s.client !== client) {
      state.current = { client, asked: s.asked, deaf: false };
      setCopies([]);
    }
    const mine = state.current;
    if (client === null || projectId === null || mine.deaf) return;
    const n = ++mine.asked;
    void client.call("snapshot.list", { projectId }).then(
      (r) => {
        if (state.current === mine && n === mine.asked) setCopies(r.snapshots ?? []);
      },
      (e: unknown) => {
        // A session that keeps no copies is not asked again. What was read before stays on show.
        if (e instanceof Error && NO_COPIES.test(e.message)) mine.deaf = true;
      },
    );
  }, [client, projectId]);
  useEffect(() => {
    if (ready) read();
  }, [read, head, ready]);
  return { copies, read };
}

const PART_FILE = /^parts\/([^/]+)\.part\.toml$/;

export interface Losing {
  /** The names of the parts it deletes: those made since the copy was taken. */
  parts: readonly string[];
  /** The library files it replaces, which Undo does not bring back. */
  library: readonly string[];
}

/** What going back to a copy would take away. */
export async function losingTo(client: RpcLike, projectId: string, id: string): Promise<Losing> {
  const { files } = await client.call("snapshot.restore", { projectId, id, dry_run: true });
  const library = files.flatMap((f) => (f.status === "M" && f.path.startsWith("lib/") ? [f.path] : []));
  const lost = files.flatMap((f) => (f.status === "D" ? (PART_FILE.exec(f.path)?.[1] ?? []) : []));
  if (lost.length === 0) return { parts: [], library };
  const { parts } = await client.call("part.list", { projectId });
  return { parts: lost.map((part) => parts.find((p) => p.id === part)?.name ?? part), library };
}

const listed = (names: readonly string[]): string => (names.length === 1 ? names[0]! : `${names.slice(0, -1).join(", ")} and ${names.at(-1)!}`);

/** The question before a restore that deletes parts or replaces library files. */
export function RestoreDialog({ parts, library, onRestore, onClose }: Losing & { onRestore: () => void; onClose: () => void }) {
  const cancel = useRef<HTMLButtonElement>(null);
  const one = parts.length === 1;
  return (
    <Modal
      open
      onClose={onClose}
      title={parts.length === 0 ? `Replace ${library.length === 1 ? "a library file" : `${library.length} library files`}?` : `Delete ${one ? parts[0]! : `${parts.length} parts`}?`}
      testId="snapshot-restore"
      initialFocus={cancel}
      footer={
        <>
          <button ref={cancel} type="button" className="rw-button" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="rw-button rw-button--primary" data-testid="snapshot-restore.confirm" onClick={onRestore}>
            {parts.length === 0 ? "Restore" : "Restore and delete"}
          </button>
        </>
      }
    >
      {parts.length > 0 && (
        <p>
          {listed(parts)} {one ? "was" : "were"} made after this snapshot, so going back to it deletes {one ? "it" : "them"}. Undo brings {one ? "it" : "them"} back.
        </p>
      )}
      {library.length > 0 && (
        <p data-testid="snapshot-restore.library">
          {listed(library)} {library.length === 1 ? "is" : "are"} replaced by what the snapshot has. Undo does not bring library files back; a copy of what is there now is kept in .rw/conflicts.
        </p>
      )}
    </Modal>
  );
}

/** Day and time by the person's own clock: `Apr 12, 2026, 3:20 PM`. */
const when = (iso: string): string => {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleString("en-US", { month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit" });
};

export interface SnapshotsProps {
  copies: readonly ProjectCopy[];
  steps: DeepReadonly<{ number: number; name: string }[]>;
  /** A restore is on its way. */
  busy: boolean;
  onOpen: () => void;
  onRestore: (id: string) => void;
}

export function Snapshots({ copies, steps, busy, onOpen, onRestore }: SnapshotsProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent): void => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setOpen(false);
      root.current?.querySelector("button")?.focus();
    };
    window.addEventListener("pointerdown", outside);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", outside);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);
  if (copies.length === 0) return null;
  return (
    <div className="rw-history__menu" ref={root}>
      <button
        type="button"
        className="rw-button"
        data-testid="history.snapshots"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => {
          if (!open) onOpen();
          setOpen(!open);
        }}
      >
        <Icon name="history" size={18} />
        Snapshots
      </button>
      {open && (
        <div className="rw-history__popover rw-snapshots" role="dialog" aria-label="Snapshots" data-rw-overlay="" data-testid="history.snapshots-list">
          <p className="rw-snapshots__about">The project as it was before the agent started each of its turns.</p>
          <ul className="rw-snapshots__list">
            {copies.map((c) => {
              const step = steps.find((s) => s.number === c.step);
              const after = c.step == null ? "Before the first step" : `After step ${stepLabel(c.step)}${step === undefined ? "" : ` · ${step.name}`}`;
              return (
                <li key={c.id} className="rw-snapshots__row" data-testid="history.snapshot" data-snapshot={c.id}>
                  <span className="rw-snapshots__text">
                    <span className="rw-snapshots__name" title={after}>
                      {after}
                    </span>
                    <time className="rw-snapshots__date" dateTime={c.ts}>
                      {when(c.ts)}
                    </time>
                  </span>
                  <button
                    type="button"
                    className="rw-button rw-button--quiet"
                    data-testid="history.snapshot.restore"
                    aria-label={`Restore the project as it was ${after.charAt(0).toLowerCase()}${after.slice(1)}`}
                    disabled={busy}
                    onClick={() => {
                      setOpen(false);
                      onRestore(c.id);
                    }}
                  >
                    Restore
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}
