/**
 * Every RPC method refuses a field it does not take, at the socket, before
 * its handler runs. A handler reads only the fields it knows, so without the
 * check a misspelled flag (`dryRun` for `dry_run`) would be dropped and the
 * request would run as a real change: a "dry run" patch, restore or run
 * delete would apply. The walk covers every registered method, so a new
 * method cannot forget the check.
 */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { RPC_METHODS } from "@rw/contracts";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { AppServer } from "../src/rpc/AppServer.ts";
import { RPC_FIELDS } from "../src/rpc/params.ts";

const validator = makeValidator();

describe("every RPC method refuses unknown fields", () => {
  let server: AppServer;
  let c: TestClient;

  beforeAll(async () => {
    server = await AppServer.start({ coreVersion: "test", stderr: "ignore" });
    c = await TestClient.connect(server.rpcUrl, validator);
  });

  afterAll(async () => {
    const violations = c?.violations ?? [];
    c?.close();
    await server?.close();
    expect(violations).toEqual([]);
  });

  it("lists the fields of every registered method", () => {
    expect(Object.keys(RPC_FIELDS).sort()).toEqual([...RPC_METHODS].sort());
  });

  for (const method of RPC_METHODS) {
    it(`${method}: an unknown field is refused before the method runs`, async () => {
      for (const extra of ["dryRun", "DRY_RUN", "bogus"]) {
        const r = await c.request(method, { projectId: "p", [extra]: true });
        // `projectId` is itself unknown to the methods that take no project; either name is refused.
        expect(r, `${method} ${extra}`).toMatchObject({ ok: false, error: { code: "invalid_params" } });
        expect(r.ok === false && r.error.message).toMatch(/: unknown field$/);
        const alone = await c.request(method, { [extra]: true });
        expect(alone, `${method} ${extra} alone`).toMatchObject({ ok: false, error: { code: "invalid_params", message: `${extra}: unknown field` } });
      }
    });

    it(`${method}: each of its own fields passes the check`, async () => {
      for (const field of RPC_FIELDS[method]) {
        // `true` is the wrong type for nearly every field, so the method refuses it later, if at all, and nothing runs.
        const r = await c.request(method, { [field]: true });
        expect(r.ok === false ? r.error.message : "", `${method} ${field}`).not.toMatch(/unknown field/);
      }
    });
  }
});
