/** The dialogs of the document list: a name for a new or a renamed part, and the question before one is deleted. */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { useAppState, type AppStore } from "../../state/store.ts";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { Modal } from "../../ui/Modal.tsx";
import { TextField } from "../../ui/TextField.tsx";
import { nameProblem, type PartEntry } from "./model.ts";

/** What the session said to the last change, inside the dialog that asked for it. */
function Refused({ store }: { store: AppStore }) {
  const problem = useAppState(store, (s) => s.parts.problem);
  if (problem === null) return null;
  return (
    <Banner tone="danger" testId="part-dialog.error">
      <DiagnosticText text={[...problem.messages, ...(problem.hint === null ? [] : [problem.hint])].join(" ")} />
    </Banner>
  );
}

export interface NamePartDialogProps {
  store: AppStore;
  title: string;
  action: string;
  initial: string;
  /** Resolves to true once written. */
  submit: (name: string) => Promise<boolean>;
  onClose: () => void;
}

export function NamePartDialog({ store, title, action, initial, submit, onClose }: NamePartDialogProps) {
  const [name, setName] = useState(initial);
  const [saving, setSaving] = useState(false);
  const formId = useId();
  const field = useRef<HTMLInputElement>(null);
  const problem = nameProblem(name);
  // The last action's refusal is not this one's.
  useEffect(() => store.getState().parts.dismissProblem(), [store]);
  const close = () => {
    store.getState().parts.dismissProblem();
    onClose();
  };
  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (saving || problem !== null) return;
    setSaving(true);
    void submit(name).then((done) => {
      setSaving(false);
      if (done) onClose();
    });
  };
  return (
    <Modal
      open
      onClose={close}
      title={title}
      testId="part-name"
      initialFocus={field}
      dismissOnEscape={!saving}
      dismissOnOutside={!saving}
      footer={
        <>
          <button type="button" className="rw-button" disabled={saving} onClick={close}>
            Cancel
          </button>
          <button type="submit" form={formId} className="rw-button rw-button--primary" data-testid="part-name.submit" disabled={saving} aria-busy={saving}>
            {action}
          </button>
        </>
      }
    >
      <form id={formId} onSubmit={onSubmit} noValidate>
        <TextField ref={field} label="Name" value={name} onChange={setName} error={problem} autoComplete="off" spellCheck={false} onFocus={(e) => e.currentTarget.select()} />
        <Refused store={store} />
      </form>
    </Modal>
  );
}

export function DeletePartDialog({ store, part, onClose }: { store: AppStore; part: PartEntry; onClose: () => void }) {
  const [saving, setSaving] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const components = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const parts = useAppState(store, (s) => s.parts.list);
  useEffect(() => store.getState().parts.dismissProblem(), [store]);
  const close = () => {
    store.getState().parts.dismissProblem();
    onClose();
  };
  const placed = (part.placed_by ?? []).map((id) => components?.find((c) => c.id === id)?.name ?? id);
  const used = (part.used_by ?? []).map((id) => parts?.find((p) => p.id === id)?.name ?? id);
  // The session refuses both; saying so first saves the person the round.
  const held = [placed.length > 0 ? `It is placed in the rocket as ${placed.join(", ")}.` : null, used.length > 0 ? `It is used by ${used.join(", ")}.` : null].filter((x) => x !== null);
  return (
    <Modal
      open
      onClose={close}
      title={`Delete ${part.name}?`}
      testId="part-delete"
      initialFocus={cancel}
      dismissOnEscape={!saving}
      dismissOnOutside={!saving}
      footer={
        <>
          <button ref={cancel} type="button" className="rw-button" disabled={saving} onClick={close}>
            Cancel
          </button>
          <button
            type="button"
            className="rw-button rw-button--primary"
            data-testid="part-delete.confirm"
            disabled={saving || held.length > 0}
            aria-busy={saving}
            onClick={() => {
              setSaving(true);
              void store
                .getState()
                .parts.remove(part.id)
                .then((done) => {
                  setSaving(false);
                  if (done) onClose();
                });
            }}
          >
            Delete
          </button>
        </>
      }
    >
      {held.length > 0 ? <p data-testid="part-delete.held">{`${held.join(" ")} Take it out there first.`}</p> : <p>The part and its {part.features === 1 ? "feature" : `${part.features} features`} go. Undo brings them back.</p>}
      <Refused store={store} />
    </Modal>
  );
}
