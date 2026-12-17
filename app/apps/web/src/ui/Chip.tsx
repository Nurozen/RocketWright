/**
 * Removable chips in a box, with an optional control at the box's end (R7.4:
 * the Export parts panel's Components, mockups 04-08). Each chip's remove
 * button is named after the chip, so a person and a drive find it alike.
 */
import type { ReactNode } from "react";
import { Icon } from "../shell/Icon.tsx";
import "./chip.css";

export interface ChipProps {
  label: string;
  /** Before the label: a part thumbnail or icon. */
  leading?: ReactNode;
  onRemove?: (() => void) | undefined;
  testId?: string | undefined;
  /** `data-id`, what the chip stands for. */
  id?: string | undefined;
  disabled?: boolean | undefined;
}

export function Chip({ label, leading, onRemove, testId, id, disabled }: ChipProps) {
  return (
    <span className="rw-ui-chip" data-testid={testId} data-id={id}>
      {leading !== undefined && <span className="rw-ui-chip__leading">{leading}</span>}
      <span className="rw-ui-chip__label">{label}</span>
      {onRemove !== undefined && (
        <button type="button" className="rw-ui-chip__remove" aria-label={`Remove ${label}`} disabled={disabled} onClick={onRemove}>
          <Icon name="close" size={14} />
        </button>
      )}
    </span>
  );
}

export interface ChipBoxProps {
  /** Accessible name of the group. */
  label: string;
  children: ReactNode;
  /** Shown when there are no chips. */
  empty?: ReactNode;
  /** At the box's end, such as a menu to add another. */
  trailing?: ReactNode;
  count: number;
  testId?: string | undefined;
}

export function ChipBox({ label, children, empty, trailing, count, testId }: ChipBoxProps) {
  return (
    <div className="rw-ui-chipbox" role="group" aria-label={label} data-testid={testId} data-count={count}>
      <div className="rw-ui-chipbox__chips">{count === 0 ? <span className="rw-ui-chipbox__empty">{empty}</span> : children}</div>
      {trailing !== undefined && <div className="rw-ui-chipbox__trailing">{trailing}</div>}
    </div>
  );
}
