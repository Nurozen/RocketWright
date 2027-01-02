/**
 * A part whose numbers another version of the CAD kernel worked out
 * (`PartUpgrade`): what this version makes of it, and, where that is another
 * thing and can be had, the way to take it. Nothing of the part is written
 * over before the person says so.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { Icon } from "../../shell/Icon.tsx";
import type { PartDoc, PartEntry } from "./model.ts";
import { inUnits } from "./partUnits.ts";

type Upgrade = DeepReadonly<schema.PartUpgrade>;

/**
 * `v0.79.0@5aa5a232+579d1e6c2bee.2` as `0.79.0`; where the versions are the
 * same, with what tells the two apart: the kernel's build, or the CAD
 * worker's after the `+`.
 */
export function kernelNames({ built_with, now }: Pick<Upgrade, "built_with" | "now">): { was: string; now: string } {
  const read = (pin: string) => {
    const [version = "", build = ""] = pin.split("@");
    const [kernel = "", worker = ""] = build.split("+");
    // A build is known by eight letters of it; the worker's has a count of its own behind them.
    return { version: version.replace(/^v(?=\d)/, ""), kernel: kernel.slice(0, 8), worker: worker.replace(/^(\w{8})\w*/, "$1") };
  };
  const [a, b] = [read(built_with), read(now)];
  const say = (x: typeof a): string => (a.version !== b.version ? x.version : a.kernel !== b.kernel ? `${x.version} (${x.kernel})` : `${x.version} (worker ${x.worker || x.kernel})`);
  return { was: say(a), now: say(b) };
}

/** A change in words for a person: the features by name, and nothing about the lasting names, which are nobody's words. */
export function changeWords(changes: readonly string[], doc: PartDoc | null): string[] {
  return changes.flatMap((c) => {
    if (/^names that are (gone|new): /.test(c)) return [];
    const said = c
      .replace(/\bmm\^(\d)/g, (_, n: string) => (n === "3" ? "mm³" : "mm²"))
      .replace(/`([^`]+)`/g, (_, id: string) => doc?.features.find((f) => f.id === id)?.name ?? id)
      .replace(/\[(-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\]/g, "($1, $2, $3)");
    return [said.charAt(0).toUpperCase() + said.slice(1)];
  });
}

/** The line in Measure's numbers of the whole part: who worked them out, when it was not this version. */
export function upgradeLine(u: Upgrade): string | null {
  const { was, now } = kernelNames(u);
  if (u.result === "agrees") return `Worked out by CAD kernel ${was}. This version's, ${now}, makes the same of it.`;
  return u.result === "waiting" ? `Worked out by CAD kernel ${was}. It is still to be compared with this version's, ${now}.` : null;
}

export function PartUpgradeNote({ store, entry, doc }: { store: AppStore; entry: PartEntry; doc: PartDoc | null }) {
  const units = useAppState(store, (s) => s.ui.units);
  const busy = useAppState(store, (s) => s.parts.busy);
  // A dialog or a sketch is open on the part as it is; taking new numbers waits for it.
  const open = useAppState(store, (s) => s.parts.dialog !== null || s.parts.sketch !== null);
  const u = doc?.upgrade ?? entry.upgrade ?? null;
  if (u === null || u.result === "agrees" || u.result === "waiting") return null;
  const { was, now } = kernelNames(u);
  const changes = changeWords(u.changes ?? [], doc);
  return (
    <div className="rw-part-view__note rw-part-upgrade" data-tone="warning" data-testid="parts.upgrade" data-result={u.result} role="status">
      <Icon name="alert" size={18} />
      <div>
        <p className="rw-part-upgrade__title">{u.result === "differs" ? "This version builds the part differently" : "This version cannot build the part"}</p>
        <p>
          CAD kernel {was} worked out its numbers; this version has {now}. They stay as they are{u.result === "differs" ? " until you take the new ones" : ""}.
        </p>
        {changes.length > 0 && (
          <ul className="rw-part-upgrade__changes" data-testid="parts.upgrade.changes">
            {changes.map((c) => (
              <li key={c}>{inUnits(c, units)}</li>
            ))}
          </ul>
        )}
        {doc?.rebuilt != null && (
          <button type="button" className="rw-button rw-button--small" data-testid="parts.upgrade.accept" disabled={busy || open} title={open ? "Accept or cancel what is open first" : undefined} onClick={() => void store.getState().parts.acceptRebuilt(entry.id)}>
            Use the new numbers
          </button>
        )}
      </div>
    </div>
  );
}
