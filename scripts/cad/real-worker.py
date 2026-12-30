#!/usr/bin/env python3
"""Drives the part commands against the real CAD worker, on the lit rocket's sled.

  scripts/cad/real-worker.py [--judge] [--keep DIR]

Imports the part into a copy of fixtures/simple under /tmp, builds it, measures it, finds things on
it by a point, edits it from 150 to 170 mm and back, and exports STEP, STL and 3MF at both lengths.
The volumes are the brief's, worked out by hand. Every other test of these commands uses a stand-in
for the kernel (crates/rw-cli/tests/parts.rs), so this is what shows that the two fit together.

RW_BIN names the CLI (default: target/rw-plain/rocketwright, `make bin-plain`). It starts the worker
beside it (`make cad-worker`) or the one RW_CAD_WORKER names. --judge also has the print judge
compare the files with the gold ones (tests/bar/cad/README.md says what it needs); --keep leaves
them in DIR. Prints one line for each step and ends with 1 at the first that is wrong.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
BIN = os.path.abspath(os.environ.get("RW_BIN", ROOT / "target/rw-plain/rocketwright"))
PART = "electronics_sled"
# Of the sled 150 and 170 mm long, in mm^3.
VOLUMES = {150: 48731.119080, 170: 54471.987177}


class Wrong(Exception):
    pass


def check(ok, what):
    if not ok:
        raise Wrong(what)


def near(got, want, off, what):
    check(got is not None and abs(got - want) <= off, f"{what} is {got}, not {want}")


def said(what, start):
    print(f"ok    {what} ({time.monotonic() - start:.1f} s)", flush=True)


class Project:
    def __init__(self, root):
        self.root = root

    def rw(self, *args, code=0):
        run = subprocess.run([BIN, "--project", str(self.root), *args, "--json"],
                             cwd=self.root, capture_output=True, text=True)
        check(run.returncode == code,
              f"rw {' '.join(args)} ended with {run.returncode}: {run.stdout[-3000:]} {run.stderr[-3000:]}")
        # What was asked for wrongly is answered on stderr.
        return json.loads(run.stdout or run.stderr)

    def edit(self, *ops, more=(), code=0):
        return self.rw("part", "edit", PART, json.dumps(ops), *more, code=code)

    def listed(self):
        parts = {p["id"]: p for p in self.rw("part", "list")["parts"]}
        check(PART in parts, f"the project has {sorted(parts)}")
        return parts[PART]


def sled(project):
    start = time.monotonic()
    p = project.listed()
    check(p["state"] == "pending", f"before it is built the part is {p['state']}")
    whole = project.rw("part", "measure", PART, "--density", "1240")
    near(whole["numbers"]["volume_mm3"], VOLUMES[150], 1e-3, "the volume")
    near(whole["mass_kg"], VOLUMES[150] * 1240e-9, 1e-8, "the mass")
    check(whole["numbers"]["bodies"] == 1, "the sled is one body")
    # What a read builds is kept: the part is not left reading as unbuilt.
    p = project.listed()
    check(p["state"] == "current", f"after a measurement built it the part is {p['state']}")
    said("built and measured whole", start)

    start = time.monotonic()
    got = project.rw("part", "get", PART)
    states = {f["id"]: f["status"] for f in got["features"]}
    check(set(states.values()) == {"ok"}, f"the features are {states}")
    check(len(got["bodies"]) == 1 and len(got["meshes"]) == 1, "one body has one mesh")
    names = project.rw("part", "names", PART, "--limit", "1000")
    inexact = [n["name"] for n in names["names"] if not n["exact"]]
    check(not inexact and names["total"] > 100, f"{names['total']} names, not exact: {inexact}")
    said(f"got, with {names['total']} names, all exact", start)

    # By a point on it, and by the label and the name that gives.
    start = time.monotonic()
    walls = project.rw("part", "measure", PART, "face=113,18,10", "face=113,-18,10")
    near(walls["distance_mm"], 36, 1e-6, "the space between the walls")
    near(walls["angle_deg"], 0, 1e-6, "the angle between the walls")
    rail = project.rw("part", "measure", PART, "face=75,20,-13")
    near(rail["radius_mm"], 5.5, 1e-9, "the radius of a rail")
    top = project.rw("part", "measure", PART, "face=113,19,20")
    near(top["radius_mm"], 1, 1e-9, "the round top of a wall")
    again = project.rw("part", "measure", PART, "face=" + top["a"]["name"])
    check(again["area_mm2"] == top["area_mm2"], "a face by its name is the one at the point")
    edge = project.rw("part", "measure", PART, "edge=148,20,10")
    near(edge["length_mm"], 19, 1e-6, "the end edge of a wall")
    reach = project.rw("part", "measure", PART, "body=75,20,-12", "plane=xy")
    near(reach["distance_mm"], 0, 1e-9, "the distance to a plane the part crosses")
    nothing = project.rw("part", "measure", PART, "face=0,0,500", code=1)
    check(nothing["error"]["code"] == "not_found", f"a face that is not there: {nothing}")
    said("measured by points and names", start)

    start = time.monotonic()
    lock = project.root / "parts" / "parts.lock.toml"
    rows, document = lock.read_bytes(), (project.root / "parts" / f"{PART}.part.toml").read_bytes()
    end = {"edge": [148, 20, 10]}
    round_end = {"op": "add_feature", "name": "Wall end", "feature":
                 {"kind": "fillet", "edges": [end], "radius": "0.5 mm"}}
    tried = project.edit(round_end, more=["--dry-run"])
    # A square corner less a quarter round, up both 19 mm sides of the wall's end and, as rounds follow
    # tangent edges, over its half-round top of radius 1.
    corner, inset = (1 - math.pi / 4) * 0.25, 0.5 * (10 - 3 * math.pi) / (12 - 3 * math.pi)
    less = corner * (2 * 19 + math.pi * (1 - inset))
    check("refused" not in tried, f"the round was refused: {tried}")
    near(VOLUMES[150] - tried["numbers"]["volume_mm3"], less, 1e-3, "what the round takes off")
    round_end["feature"]["radius"] = "30 mm"
    refused = project.edit(round_end, more=["--dry-run"], code=1)
    check("it builds with a radius of 1 mm" in refused["refused"]["hint"], f"too large a round: {refused}")
    check(lock.read_bytes() == rows, "a dry run wrote a row")
    check((project.root / "parts" / f"{PART}.part.toml").read_bytes() == document, "a dry run wrote the document")
    said("tried a round at a picked edge; refused one of 30 mm", start)


def lengthen(project, length):
    start = time.monotonic()
    out = project.edit({"op": "set_param", "name": "sled_length", "value": f"{length} mm"},
                       more=["--expect", '{"bodies": 1}'])
    check(out["applied"], f"the edit was refused: {out}")
    near(out["numbers"]["volume_mm3"], VOLUMES[length], 1e-3, "the volume")
    p = project.listed()
    check(p["state"] == "current", f"after the edit the part is {p['state']}")
    near(p["numbers"]["max_mm"][0], length, 1e-6, "the far end")
    far = project.rw("part", "measure", PART, f"face={length - 37},19,20", "plane=yz")
    near(far["distance_mm"], length - 72, 1e-6, "where the walls start")
    said(f"edited to {length} mm and rebuilt", start)


def stl_volume(data):
    (n,) = struct.unpack_from("<I", data, 80)
    check(len(data) == 84 + 50 * n, "the STL is as long as it says")
    six = 0.0
    for t in range(n):
        a, b, c = (struct.unpack_from("<3f", data, 96 + 50 * t + 12 * k) for k in range(3))
        six += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
    return six / 6


def export(project, length, keep, judge):
    start = time.monotonic()
    files = {}
    for form in ["step", "stl", "3mf"]:
        name = f"exports/{length}/{PART}.{form}"
        # An STL export writes one file for each body, into a folder.
        ask = f"exports/{length}/" if form == "stl" else name
        out = project.rw("export", form, ask, "--part", PART)
        check(len(out["files"]) == 1, f"one body is one file: {out['files']}")
        path = project.root / out["files"][0]["path"]
        data = path.read_bytes()
        check(hashlib.sha256(data).hexdigest() == out["files"][0]["sha256"], "the file is the one it says")
        near(out["solids"][0]["volume_mm3"], VOLUMES[length], 1e-3, f"the volume of the {form}")
        files[form] = path
        if form == "step":
            kinds = out["solids"][0]["faces_by_surface"]
            check(data.startswith(b"ISO-10303-21;") and set(kinds) == {"plane", "cylinder"},
                  f"the STEP file has {kinds}")
        elif form == "stl":
            near(stl_volume(data) / VOLUMES[length], 1, 1e-3, "the volume under the triangles")
        else:
            with zipfile.ZipFile(path) as z:
                check(z.testzip() is None and "3D/3dmodel.model" in z.namelist(), "the 3MF is a package")
    said(f"exported at {length} mm", start)
    if keep:
        shutil.copytree(project.root / "exports", keep, dirs_exist_ok=True)
    if judge:
        gold = "sled" if length == 150 else f"sled-L{length}"
        run = subprocess.run([ROOT / "tests/bar/cad/judge.sh", "--gold", gold, "--step", files["step"],
                              "--stl", files["stl"], "--threemf", files["3mf"]],
                             capture_output=True, text=True)
        if keep:
            (pathlib.Path(keep) / f"judge-{length}.txt").write_text(run.stdout + run.stderr)
        check(run.returncode == 0, f"the judge says of {gold}:\n{run.stdout}{run.stderr}")
        said(f"the judge passes it as {gold}", start)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--judge", action="store_true")
    args.add_argument("--keep", metavar="DIR")
    args = args.parse_args()
    with tempfile.TemporaryDirectory(prefix="rw-real-worker.", dir="/tmp") as tmp:
        root = pathlib.Path(tmp).resolve() / "sled"
        shutil.copytree(ROOT / "fixtures/simple", root, ignore=shutil.ignore_patterns(".rw"))
        (root / "parts").mkdir(exist_ok=True)
        shutil.copy(ROOT / f"crates/rw-part/tests/data/{PART}.part.toml", root / "parts")
        project = Project(root)
        try:
            sled(project)
            for length in [170, 150]:
                lengthen(project, length)
                export(project, length, args.keep, args.judge)
        except Wrong as e:
            print(f"FAIL  {e}", flush=True)
            return 1
    return 0


sys.exit(main())
