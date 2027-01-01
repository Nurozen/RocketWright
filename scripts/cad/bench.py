#!/usr/bin/env python3
"""The time budgets of custom parts (R11), measured on this machine (`make cad-bench`).

  scripts/cad/bench.py [--only NAME[,NAME]] [--runs N] [--json FILE]

A report and not a gate: it ends with 0 when a budget is missed and says so in its table. Each line
has the time by the clock beside the time the processor worked, for the clock counts whatever else the
machine does. The load is in the heading.

  drag      R11.1  600 frames of a drag in a sketch of 100 curves with 150 constraints and dimensions,
                   each from the question to its answer, as the page asks; what the page then draws is
                   not in it. And the same with 200 curves, which has no budget
  rebuild   R11.2  one parameter of the gold sled changed: from the call to its mesh on disk and read
  batch     R11.5  ten operations on the sled in one call
  open      R11.6  the lit rocket with ten custom parts, against the same rocket without them: from
                   starting the program to the evaluated rocket and every mesh. Three ways: `warm`, as it
                   was closed; `clone`, with its part locks and nothing the program keeps for itself;
                   `never built`
  memory    R1.6   the most memory the worker has had after rebuilding the sled once, 20 and 160 times:
                   it levels off, or something is kept without a bound
  bytes     R1.6   the digest of each gold part's STEP and STL file, written by two processes: the
                   same on one machine (D11), and to be compared by eye with another machine's
  size      R1.6   the CLI and the worker, and what each is without its symbols

The solver's share of a drag is measured by the worker's own test, `frame_rate`
(cad/crates/rw-cad-worker/tests/worker.rs); hovering and orbiting (R11.3, R11.4) by the page's.

RW_BIN names the CLI (default: target/release/rocketwright, which `make bin-shipped` builds as the app
ships it). Without one only what is no time is measured, with target/rw-plain/rocketwright: that one is
built for testing, and the session in it takes five to ten times as long. No such build is timed,
whatever its name and wherever it was copied to. The CLI starts the worker beside it or the one
RW_CAD_WORKER names.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/bar"))
from cpu_work import children, work  # noqa: E402

SLED = ROOT / "crates/rw-part/tests/data/electronics_sled.part.toml"
LIT = ROOT / "fixtures/night-launch-lit"


SHIPPED, PLAIN = (ROOT / "target" / d / "rocketwright" for d in ["release", "rw-plain"])
BIN = os.path.abspath(os.environ.get("RW_BIN") or (SHIPPED if SHIPPED.exists() else PLAIN))


def for_testing():
    """Whether the CLI is a build for testing. Such a build counts with care, and has the words for it."""
    return b"attempt to add with overflow" in pathlib.Path(BIN).read_bytes()


def worker_bin():
    return pathlib.Path(os.environ.get("RW_CAD_WORKER") or pathlib.Path(BIN).with_name("rw-cad-worker"))


class Open:
    """An open project: `rocketwright mcp`, spoken to as an agent's program does."""

    def __init__(self, root, *more):
        self.root = root
        env = {**os.environ, "RW_CAD_WORKER": str(worker_bin()), "RW_USER_DATA_DIR": str(root / ".user")}
        self.child = subprocess.Popen([BIN, "mcp", "--project", str(root), *more], stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
        self.next = 0
        self.ask("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                "clientInfo": {"name": "bench", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.child.stdin.write(json.dumps(message).encode() + b"\n")
        self.child.stdin.flush()

    def ask(self, method, params):
        self.next += 1
        self.send({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params})
        for line in self.child.stdout:
            reply = json.loads(line)
            if reply.get("id") == self.next and "method" not in reply:
                if "error" in reply:
                    sys.exit(f"{method} {params}: {reply['error']}")
                return reply["result"]
        sys.exit("the program ended")

    def call(self, tool, **arguments):
        reply = self.ask("tools/call", {"name": tool, "arguments": arguments})
        said = reply.get("structuredContent")
        if reply.get("isError") or said is None:
            sys.exit(f"{tool} {str(arguments)[:300]}: {str(reply)[:2000]}")
        return said

    def pids(self):
        """This program and the worker it started."""
        return self.child.pid, [pid for pid, name in children(self.child.pid) if "rw-cad-worker" in name]

    def spent(self):
        """ms of processor time so far, of the program and of its workers."""
        own, workers = self.pids()
        return work(own)["cpu_ms"], sum(work(w)["cpu_ms"] for w in workers)

    def meshes(self, part):
        """The part as it is, its meshes read from where the page's server reads them."""
        while (got := self.call("part_get", part=part, meshes=True))["state"] == "building":
            time.sleep(0.02)
        if got["state"] not in ("current", "differs") or not got["meshes"]:
            sys.exit(f"{part} is {got['state']}: {got.get('state_message')}")
        for m in got["meshes"]:
            (self.root / ".rw/cache/parts" / f"{m['key']}.rwmesh").read_bytes()
        return got

    def close(self):
        self.child.stdin.close()
        self.child.wait(60)


def simple(tmp, name):
    """The plain rocket with the gold sled."""
    root = tmp / name
    shutil.copytree(ROOT / "fixtures/simple", root, ignore=shutil.ignore_patterns(".rw"))
    (root / "parts").mkdir(exist_ok=True)
    shutil.copy(SLED, root / "parts")
    return root


def timed(project, what):
    """Runs `what`, and gives ms by the clock, of the program and of the worker."""
    before, start = project.spent(), time.monotonic()
    what()
    ms = (time.monotonic() - start) * 1000
    after = project.spent()
    return ms, after[0] - before[0], after[1] - before[1]


def middle(runs):
    """The run in the middle by the clock, and the worst."""
    runs = sorted(runs)
    return runs[len(runs) // 2], runs[-1]


def plates(n):
    """A part with rounded plates in a row, each pinned to the next: five lines and arcs apiece (the sketch
    of `row_of_plates` in the worker's tests). The plates are numbered from 1, their points p10 to p15."""
    points, curves, rules, sizes = [], [], [], []
    rule = lambda kind, *of: rules.append({"type": kind, "of": list(of)})  # noqa: E731
    for i in range(n):
        x, own = 25.0 * i, 10 * (i + 1)
        for k, (dx, y) in enumerate([(0, 0), (20, 0), (20, 9), (17, 12), (0, 12), (17, 9)]):
            points.append({"id": f"p{own + k}", "type": "point", "at": [x + dx, y]})
        for k, (a, b) in enumerate([(0, 1), (1, 2), (3, 4), (4, 0)]):
            curves.append({"id": f"l{own + k}", "type": "line", "start": f"p{own + a}", "end": f"p{own + b}"})
            rule("vertical" if k % 2 else "horizontal", f"l{own + k}")
        curves.append({"id": f"a{own}", "type": "arc", "center": f"p{own + 5}", "start": f"p{own + 2}", "end": f"p{own + 3}"})
        rule("tangent", f"l{own + 1}", f"a{own}")
        rule("tangent", f"l{own + 2}", f"a{own}")
        if i + 1 < n:
            rule("equal", f"a{own}", f"a{own + 10}")
            if i % 2 == 0:
                sizes.append({"type": "distance", "of": [f"p{own + 1}", f"p{own + 10}"], "value": "5 mm", "along": "x"})
    rule("coincident", "p10", "origin")
    sketch = {"kind": "sketch", "on": {"plane": "xy"}, "entities": points + curves, "constraints": rules, "dimensions": sizes}
    return [{"op": "create_part", "name": f"Plates {n}"}, {"op": "add_feature", "name": "Plates", "feature": sketch}]


def drag(tmp, _):
    frames, budget = 600, 33
    p = Open(simple(tmp, "drag"), "--app")
    for n in (20, 40):
        part = f"plates{n}"
        p.call("part_edit", part=part, ops=plates(n))
        sketch = p.call("part_get", part=part)["features"][0]
        # A corner of the middle plate is led around; the session has numbered it anew.
        start = [25.0 * (n // 2 - 1), 12.0]
        of = next(e["id"] for e in sketch["fields"]["entities"] if e.get("at") == start)
        drawing = p.call("part_sketch", part=part, feature=sketch["id"])["drawing"]
        took, before = [], p.spent()
        for i in range(frames):
            turn = (i + 1) / frames * math.tau * 3
            to = [start[0] + 9 * math.sin(turn), start[1] + 6 * (math.cos(turn) - 1)]
            begun = time.perf_counter()
            p.call("part_sketch", part=part, drawing=drawing, drag={"of": of, "to": to})
            took.append((time.perf_counter() - begun) * 1000)
        own, worker = ((b - a) / frames for a, b in zip(before, p.spent()))
        took.sort()
        half, most = took[frames // 2], took[frames * 95 // 100]
        kept = f"{budget} allowed, {'met' if most <= budget else 'MISSED'}" if n == 20 else "no budget"
        print(f"- R11.1 a corner dragged among {5 * n} curves and {7 * n + n // 2} constraints and dimensions: {half:.1f} ms "
              f"a frame, 95 of 100 within {most:.1f} ({kept}); of the processor {own:.1f} ms of the program "
              f"and {worker:.1f} of the worker")
    p.close()
    return []


PART = "electronics_sled"


def rebuild(tmp, runs):
    p = Open(simple(tmp, "rebuild"))
    p.meshes(PART)
    took = []
    for n in range(runs):
        def edit():
            out = p.call("part_edit", part=PART, ops=[{"op": "set_param", "name": "sled_length",
                                                       "value": f"{150.1 + n / 10:.1f} mm"}])
            if not out["applied"]:
                sys.exit(f"the edit was refused: {out}")
            p.meshes(PART)
        took.append(timed(p, edit))
    p.close()
    return [("R11.2 the sled, one parameter changed", took, 1500)]


def ten(n):
    """Ten operations of the kind an agent sends together."""
    return [
        {"op": "describe_part", "description": f"Sled, version {n}"},
        {"op": "set_param", "name": "sled_length", "value": f"{152 + n} mm"},
        {"op": "set_param", "name": "wall_height", "value": f"{21 + n / 10:.1f} mm"},
        {"op": "set_param", "name": f"vent_step_{n}", "value": "7 mm"},
        {"op": "add_feature", "name": f"Vent layout {n}", "feature": {
            "kind": "sketch", "on": {"plane": "xy"}, "entities": [
                {"id": "m", "type": "point", "at": [92, 0]},
                {"id": "c", "type": "circle", "center": "m", "radius": 2 + n / 10}]}},
        {"op": "add_feature", "name": f"Vent {n}", "feature": {
            "kind": "extrude", "profiles": {"sketch": f"Vent layout {n}"}, "operation": "remove",
            "extent": "through_all", "both_sides": True}},
        {"op": "add_feature", "name": f"Vents {n}", "feature": {
            "kind": "linear_pattern", "features": [{"feature": f"Vent {n}"}], "direction": {"axis": "x"},
            "count": 3, "spacing": f"= params.vent_step_{n}"}},
        {"op": "rename_feature", "feature": f"Vents {n}", "name": f"Row of vents {n}"},
        {"op": "suppress_feature", "feature": f"Row of vents {n}", "suppressed": True},
        {"op": "suppress_feature", "feature": f"Row of vents {n}", "suppressed": False},
    ]


def batch(tmp, runs):
    p = Open(simple(tmp, "batch"))
    p.meshes(PART)
    took = []
    for n in range(runs):
        def edit():
            out = p.call("part_edit", part=PART, ops=ten(n))
            if not out["applied"]:
                sys.exit(f"the batch was refused: {json.dumps(out)[:3000]}")
        took.append(timed(p, edit))
        undo = [{"op": "delete_feature", "feature": f} for f in (f"Row of vents {n}", f"Vent {n}", f"Vent layout {n}")]
        undo.append({"op": "delete_param", "name": f"vent_step_{n}"})
        if not p.call("part_edit", part=PART, ops=undo)["applied"]:
            sys.exit("the batch could not be taken back")
    p.close()
    return [("R11.5 ten operations on the sled", took, 5000)]


def cli(root, *args):
    env = {**os.environ, "RW_CAD_WORKER": str(worker_bin()), "RW_USER_DATA_DIR": str(root / ".user")}
    run = subprocess.run([BIN, "--project", str(root), *args, "--json"], cwd=root, capture_output=True, text=True, env=env)
    if run.returncode:
        sys.exit(f"rw {' '.join(args)[:300]}: {run.stdout[-2000:]}{run.stderr[-2000:]}")
    return json.loads(run.stdout)


# Where six more parts go: in the free front half of the airframe, none in another's way. Each is one of
# the lit rocket's with a length of its own, so that no two are one build.
MORE = [("carrier", "280 mm", "80 mm", "10 mm"), ("carrier", "280 mm", "82 mm", "95 mm"),
        ("carrier", "280 mm", "84 mm", "182 mm"), ("led", "16.6 mm", "17 mm", "40 mm"),
        ("led", "16.6 mm", "18 mm", "130 mm"), ("led", "16.6 mm", "19 mm", "220 mm")]


def ten_parts(tmp):
    """The lit rocket with ten custom parts in it, all built."""
    root = tmp / "ten"
    shutil.copytree(LIT, root, ignore=shutil.ignore_patterns(".rw"))
    rocket = (root / "rocket.rw.toml").read_text()
    blocks = ""
    for n, (of, was, now, at) in enumerate(MORE):
        text = (root / f"parts/{of}.part.toml").read_text()
        if text.count(f'value = "{was}"') < 1:
            sys.exit(f"{of} has no {was} to change")
        (root / f"parts/{of}_{n}.part.toml").write_text(text.replace(f'value = "{was}"', f'value = "{now}"', 1))
        blocks += (f'[c.{of}_{n}]\ntype = "part"\nattach = {{ to = "airframe.fore", at = "fore", offset = "{at}" }}\n'
                   f'material = "petg"\ndocument = "{of}_{n}"\n\n')
    before = "[materials.acetal]"
    (root / "rocket.rw.toml").write_text(rocket.replace(before, blocks + before, 1))
    cli(root, "part", "build")
    return root


def shown(root, parts):
    """From starting the program to the rocket and every mesh of `parts`."""
    start = time.monotonic()
    p = Open(root)
    model = p.call("model_get")
    seen = {}
    for part in parts:
        seen[part] = round((time.monotonic() - start) * 1000)
        p.meshes(part)
    ms = (time.monotonic() - start) * 1000
    own, workers = p.spent()
    p.close()
    assert model
    return ms, own, workers


def opening(tmp, runs):
    root = ten_parts(tmp)
    parts = sorted(p.name.removesuffix(".part.toml") for p in (root / "parts").glob("*.part.toml"))
    placed = sum(1 for c in cli(root, "part", "list")["parts"])
    if placed != 10:
        sys.exit(f"the project has {placed} parts, not 10")
    bare = tmp / "bare"
    shutil.copytree(ROOT / "fixtures/night-launch", bare, ignore=shutil.ignore_patterns(".rw"))
    shown(bare, [])
    lines = [("R11.6 the rocket without parts", [shown(bare, []) for _ in range(runs)], None)]
    least = statistics.median(t[0] for t in lines[0][1])
    shown(root, parts)
    lines.append(("R11.6 ten parts, warm", [shown(root, parts) for _ in range(runs)], least + 3000))
    took = []
    for _ in range(max(1, runs // 2)):
        shutil.rmtree(root / ".rw")
        took.append(shown(root, parts))
    lines.append(("R11.6 ten parts, a clone", took, least + 3000))
    took = []
    for _ in range(max(1, runs // 4)):
        shutil.rmtree(root / ".rw")
        (root / "parts/parts.lock.toml").unlink()
        took.append(shown(root, parts))
    lines.append(("R11.6 ten parts, never built", took, None))
    return lines


def memory(tmp, _):
    p, peaks = Open(simple(tmp, "memory")), {}
    for n in range(1, 161):
        out = p.call("part_edit", part=PART, ops=[{"op": "set_param", "name": "sled_length",
                                                   "value": f"{150 + n / 4:.2f} mm"}])
        if not out["applied"]:
            sys.exit(f"the edit was refused: {out}")
        if n in (1, 20, 160):
            peaks[n] = work(p.pids()[1][0])["peak_bytes"] / 1e6
    session = work(p.pids()[0])["peak_bytes"] / 1e6
    p.close()
    print(f"- R1.6 most memory of the worker: {peaks[1]:.0f} MB after one rebuild of the sled, {peaks[20]:.0f} MB "
          f"after 20, {peaks[160]:.0f} MB after 160; of the program with the project open: {session:.0f} MB")
    return []


def written(tmp, _):
    root = tmp / "bytes"
    shutil.copytree(LIT, root, ignore=shutil.ignore_patterns(".rw"))
    print("\n| gold part | file | sha256 | a second process |\n| --- | --- | --- | --- |")
    asks = [(part, form, ["--part", part]) for part in ["led", "light_strip", "carrier", "sled"] for form in ["step", "stl"]]
    asks.append(("light assembly", "step", ["--assembly", "--component", "carrier", "--component", "light_strip"]))
    # What is kept from the first time is taken away, so that the second process makes it itself.
    runs = []
    for n in range(2):
        shutil.rmtree(root / ".rw", ignore_errors=True)
        runs.append([cli(root, "export", form, f"exports/{n}/" + ("" if form == "stl" else f"{part}.step"), *more)
                     for part, form, more in asks])
    for (part, form, _), *outs in zip(asks, *runs):
        digests = [hashlib.sha256(b"".join((root / f["path"]).read_bytes() for f in out["files"])).hexdigest()
                   for out in outs]
        same = "same" if digests[0] == digests[1] else "DIFFERENT"
        print(f"| {part} | {form} | `{digests[0][:16]}` | {same} |")
    print()
    return []


def size(tmp, _):
    for what, path in [("CLI", pathlib.Path(BIN)), ("CAD worker", worker_bin())]:
        out = tmp / "stripped"
        run = subprocess.run(["strip", "-x" if sys.platform == "darwin" else "-s", "-o", out, path], capture_output=True)
        bare = f"{out.stat().st_size:,}" if run.returncode == 0 else "not known"
        print(f"- R1.6 size of the {what}: {path.stat().st_size:,} bytes, {bare} without symbols")
    return []


# What the clock has a say in.
TIMED = {"drag", "rebuild", "batch", "open"}
WHAT = {"size": size, "memory": memory, "bytes": written, "drag": drag, "rebuild": rebuild, "batch": batch, "open": opening}


def machine():
    if sys.platform == "darwin":
        get = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout.strip()  # noqa: E731
        chip = get("sysctl", "-n", "machdep.cpu.brand_string")
        system = f"macOS {get('sw_vers', '-productVersion')}"
    else:
        with open("/proc/cpuinfo", encoding="utf8") as f:
            chip = next((l.split(":")[1].strip() for l in f if l.startswith("model name")), platform.machine())
        system = platform.platform()
    return f"{chip}, {os.cpu_count()} cores, {system}"


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--only", default=",".join(WHAT))
    args.add_argument("--runs", type=int, default=10)
    args.add_argument("--json", metavar="FILE")
    args = args.parse_args()
    names = args.only.split(",")
    if unknown := set(names) - set(WHAT):
        sys.exit(f"nothing here is called {', '.join(sorted(unknown))}")
    if timed := [n for n in names if n in TIMED] if for_testing() else []:
        sys.exit(f"{', '.join(timed)}: {os.path.relpath(BIN, ROOT)} is a build for testing, so its times say nothing "
                 "of what ships: build one with `make bin-shipped`, or measure size,memory,bytes")
    print(f"{machine()}; load {os.getloadavg()[0]:.0f} at the start\nCLI: {os.path.relpath(BIN, ROOT)}\n")
    lines = []
    with tempfile.TemporaryDirectory(prefix="rw-cad-bench.", dir="/tmp") as tmp:
        for name in names:
            tmp_ = pathlib.Path(tmp).resolve() / name
            tmp_.mkdir()
            lines += WHAT[name](tmp_, args.runs)
    if lines:
        print("| what | runs | clock, ms: middle | worst | processor, ms: program | worker | budget, ms |\n"
              "| --- | --- | --- | --- | --- | --- | --- |")
        for what, runs, budget in lines:
            mid, worst = middle(runs)
            kept = "" if budget is None else f"{budget:.0f}, {'met' if mid[0] <= budget else 'MISSED'}"
            print(f"| {what} | {len(runs)} | {mid[0]:.0f} | {worst[0]:.0f} | {mid[1]:.0f} | {mid[2]:.0f} | {kept} |")
    print(f"\nload {os.getloadavg()[0]:.0f} at the end")
    if args.json:
        pathlib.Path(args.json).write_text(json.dumps(
            {"machine": machine(), "load": os.getloadavg(), "lines": [[w, r, b] for w, r, b in lines]}, indent=1))


main()
