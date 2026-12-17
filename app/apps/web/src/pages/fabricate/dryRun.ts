/**
 * Latest-wins dry runs (R7.4). The sidecar handles one command at a time, so
 * the panel never stacks requests: while one is out, a change only replaces
 * the one waiting, and when the answer comes the latest waiting request goes.
 * An answer is delivered only while its request is still the latest; an
 * answer to a request a change has since replaced is dropped, so what is
 * shown always answers what the panel shows.
 */

export type DryOutcome<R> = { ok: true; value: R } | { ok: false; error: unknown };

export interface LatestWins<Q> {
  /** Asks `request` (null: nothing to ask, and any waiting request is dropped). Equal to the latest by `key`, it is not asked again. */
  request(key: string | null, request: Q | null): void;
  /** Delivers nothing more. */
  dispose(): void;
  /** A request is out. */
  busy(): boolean;
}

export function latestWins<Q, R>(send: (request: Q) => Promise<R>, deliver: (key: string, outcome: DryOutcome<R>) => void, onStart?: (key: string) => void): LatestWins<Q> {
  let latest: string | null = null;
  let inFlight: string | null = null;
  let waiting: { key: string; request: Q } | null = null;
  let disposed = false;

  const start = (key: string, request: Q): void => {
    inFlight = key;
    onStart?.(key);
    let settled: DryOutcome<R>;
    // A send that throws before returning a promise is an answer like any other.
    let call: Promise<R>;
    try {
      call = send(request);
    } catch (e) {
      call = Promise.reject(e);
    }
    void call
      .then(
        (value) => (settled = { ok: true, value }),
        (error: unknown) => (settled = { ok: false, error }),
      )
      .then(() => {
        inFlight = null;
        if (disposed) return;
        if (key === latest) deliver(key, settled);
        const next = waiting;
        waiting = null;
        if (next !== null && next.key === latest) start(next.key, next.request);
      });
  };

  return {
    request(key, request) {
      if (disposed) return;
      if (key === null || request === null) {
        latest = null;
        waiting = null;
        return;
      }
      if (key === latest) return;
      latest = key;
      // Back to the question already out: its answer will do.
      if (inFlight === key) waiting = null;
      else if (inFlight !== null) waiting = { key, request };
      else start(key, request);
    },
    dispose() {
      disposed = true;
      waiting = null;
    },
    busy: () => inFlight !== null,
  };
}
