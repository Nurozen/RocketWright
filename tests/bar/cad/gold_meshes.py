#!/usr/bin/env python3
"""Make the gold meshes that are committed: the 3MF files and led.stl. Run: judge.sh --gold-meshes

RocketWright's CAD worker makes them, from the part documents of the same parts in crates/rw-part/tests/data,
through `rocketwright export` in a throwaway project. They used to be SolidCraft's own files, whose grids the judge
refuses. The judge compares them with the gold STEP files, which stay SolidCraft's, so a mesh made wrong here fails
the self-test. The light assembly is no part of its own: its file has the clear tube, the carrier and the strip
once each and places them where the brief says.

RW_BIN names the CLI (default: target/rw-plain/rocketwright, `make bin-plain`); it starts the worker beside it
(`make cad-worker`) or the one RW_CAD_WORKER names.
"""
import json
import math
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
GOLD = ROOT / "tests/bar/cad/gold/lit-rocket"
BIN = os.path.abspath(os.environ.get("RW_BIN", ROOT / "target/rw-plain/rocketwright"))
PARTS = {"sled": ("electronics_sled", "3mf"), "led": ("led", "stl"), "light-strip": ("light_strip", "3mf"),
         "carrier": ("carrier_tube", "3mf")}
TUBE = """format = 1
name = "Clear tube"

[[features]]
id = "f1"
name = "Ring"
kind = "sketch"
on = { plane = "yz" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 33 },
  { id = "c2", type = "circle", center = "p1", radius = 31.5 },
]

[[features]]
id = "f2"
name = "Tube"
kind = "extrude"
profiles = { sketch = "f1", pick = "material" }
operation = "new_body"
distance = "300 mm"
"""
# The back of a strip lies on a flat of the carrier, 5.2 from its middle to each side, and its length is
# in the middle of the tube's 300.
SEAT, STRIP_X, CARRIER_X = math.sqrt(19 ** 2 - 5.2 ** 2), (300 - 16 * 16.6) / 2, 10


def rw(project, *args):
    run = subprocess.run([BIN, "--project", str(project), *args, "--json"], cwd=project, capture_output=True, text=True)
    if run.returncode:
        sys.exit("rw %s: %s%s" % (" ".join(args), run.stdout, run.stderr))
    return json.loads(run.stdout)


def export(project, part, form):
    out = rw(project, "export", form, "out/" if form == "stl" else "out/%s.%s" % (part, form), "--part", part)
    (made,) = out["files"]
    return project / made["path"]


def turned(quarter, move):
    """A 3MF transform: a quarter turn or more about X, after moving."""
    c, s = [(1, 0), (0, 1), (-1, 0), (0, -1)][quarter]
    x, y, z = move
    rows = [(1, 0, 0), (0, c, s), (0, -s, c), (x, c * y - s * z, s * y + c * z)]
    return " ".join("%.12g" % v for row in rows for v in row)


def assembly(parts, path):
    """One package with the first object of each of `parts`: its file, its name and where it goes."""
    objects, items = [], []
    for n, (source, name, places) in enumerate(parts, 1):
        with zipfile.ZipFile(source) as z:
            rest = {i: z.read(i) for i in z.namelist() if i in ("[Content_Types].xml", "_rels/.rels")}
            model = z.read("3D/3dmodel.model").decode()
        (mesh,) = re.findall(r"<mesh>.*?</mesh>", model, re.S)
        objects.append('<object id="%d" type="model" name="%s">%s</object>' % (n, name, mesh))
        items += ['<item objectid="%d" transform="%s"/>' % (n, at) for at in places]
    text = ('<?xml version="1.0" encoding="UTF-8"?>\n<model unit="millimeter" xml:lang="en-US" '
            'xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">\n<metadata name="Application">RocketWright'
            '</metadata>\n<resources>\n%s\n</resources>\n<build>\n%s\n</build>\n</model>\n' % ("\n".join(objects), "\n".join(items)))
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in [*rest.items(), ("3D/3dmodel.model", text.encode())]:
            # A fixed date, so that the same meshes make the same file.
            z.writestr(zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0)), data, zipfile.ZIP_DEFLATED)


def main():
    with tempfile.TemporaryDirectory(prefix="rw-gold.", dir="/tmp") as tmp:
        project = pathlib.Path(tmp).resolve() / "p"
        shutil.copytree(ROOT / "fixtures/simple", project, ignore=shutil.ignore_patterns(".rw"))
        (project / "parts").mkdir(exist_ok=True)
        for part, _ in PARTS.values():
            shutil.copy(ROOT / "crates/rw-part/tests/data" / (part + ".part.toml"), project / "parts")
        (project / "parts/clear_tube.part.toml").write_text(TUBE)
        for gold, (part, form) in PARTS.items():
            shutil.copyfile(export(project, part, form), GOLD / ("%s.%s" % (gold, form)))
            print("%s.%s" % (gold, form))
        assembly([(export(project, "clear_tube", "3mf"), "Clear tube", [turned(0, (0, 0, 0))]),
                  (GOLD / "carrier.3mf", "Carrier", [turned(0, (CARRIER_X, 0, 0))]),
                  (GOLD / "light-strip.3mf", "Light strip", [turned(k, (STRIP_X, 0, SEAT)) for k in range(4)])],
                 GOLD / "light-assembly.3mf")
        print("light-assembly.3mf")


if __name__ == "__main__":
    main()
