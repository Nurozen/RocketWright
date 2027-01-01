/** The threads of an exported custom part (`ExportOut.threads`): which the file has, and which are still to be cut once the part is made. */
import { Icon } from "../../shell/Icon.tsx";
import { threadName, threadSize, threadToDo } from "../parts/threadWords.ts";
import type { ExportOut } from "./model.ts";
import "./fabricate.css";

export function ThreadLines({ out, testId }: { out: ExportOut | null; testId: string }) {
  const threads = out?.threads ?? [];
  if (threads.length === 0) return null;
  return (
    <ul className="rw-fab-threads" aria-label="Threads" data-testid={testId} data-to-do={threads.filter((t) => !t.modelled).length}>
      {threads.map((t, i) => {
        const left = threadToDo(t);
        return (
          <li key={`${t.feature ?? ""}:${i}`} className="rw-fab-line" data-tone={left === null ? undefined : "warning"} data-testid={`${testId}.line`}>
            <Icon name={left === null ? "screw-thread" : "alert"} size={18} />
            <span>
              {t.feature == null ? "" : `${t.feature} · `}
              {threadName(t)} {left === null ? "is in the file" : `is not in the file: ${left}`}
              <span className="rw-fab-threads__size">{threadSize(t).replace(/^p/, "P")}</span>
            </span>
          </li>
        );
      })}
    </ul>
  );
}
