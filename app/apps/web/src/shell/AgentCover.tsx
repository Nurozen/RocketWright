/**
 * A page's panel docked over the agent pane (R7.4: Fabricate's Export parts).
 * The pane underneath stays mounted and running; the cover is marked
 * `data-rw-overlay`, so on the desktop main hides the native chat view and
 * the pane shows its snapshot (D11), and the shell treats the chat as
 * covered: Undo, Redo and Delete are off (deviation 19). The header's close
 * button and the footer's Cancel leave for the page the panel was opened
 * from; while any thread waits on an approval the header shows a badge that
 * goes to that chat.
 */
import { createContext, useContext, useId, type ReactNode } from "react";
import { CloseButton } from "../ui/Popover.tsx";
import "./agentCover.css";

/** What a page puts over the agent pane (`PageSlots.agentCover`). */
export interface AgentCoverSlot {
  title: string;
  body: ReactNode;
  /** Pinned to the bottom. Its Cancel takes the header's close from `useCloseCover`. */
  footer?: ReactNode;
  testId?: string;
  /** The cover's `data-mode` (Fabricate: `options` or `result`), for the bar tooling. */
  mode?: string;
}

export interface AgentCoverProps extends AgentCoverSlot {
  /** A thread waiting on an approval, or null: its title names the badge. */
  approval: { title: string } | null;
  onOpenApproval: () => void;
  onClose: () => void;
}

const CloseCover = createContext<() => void>(() => undefined);

/** The cover's close (its header's ×): leaves for the page it was opened from. For the panel's own Cancel. */
export function useCloseCover(): () => void {
  return useContext(CloseCover);
}

export function AgentCover({ title, body, footer, testId = "agent.cover", mode, approval, onOpenApproval, onClose }: AgentCoverProps) {
  const titleId = useId();
  return (
    <CloseCover.Provider value={onClose}>
      <section className="rw-agent-cover" data-rw-overlay="" data-testid={testId} data-mode={mode} aria-labelledby={titleId}>
        <header className="rw-agent-cover__head">
          <h2 id={titleId} className="rw-agent-cover__title">
            {title}
          </h2>
          {approval !== null && (
            <button
              type="button"
              className="rw-agent-cover__badge"
              data-testid="agent.cover-approval"
              title={`${approval.title} is waiting for your approval`}
              aria-label={`Approval needed in ${approval.title}: open the chat`}
              onClick={onOpenApproval}
            >
              <span className="rw-agent-cover__dot" aria-hidden />
              Approval needed
            </button>
          )}
          <CloseButton onClick={onClose} label={`Close ${title}`} />
        </header>
        <div className="rw-agent-cover__body">{body}</div>
        {footer !== undefined && footer !== null && <footer className="rw-agent-cover__footer">{footer}</footer>}
      </section>
    </CloseCover.Provider>
  );
}
