#!/usr/bin/env python3
"""Make the gold STL files from the gold STEP files. Run: judge.sh --coarsen <folder>

They are not committed: selftest.py and make_metrics.py make them in a temporary folder. SolidCraft's own
STL files came to 28 MB, and most of it was grids that the judge now refuses. The judge takes every number it compares with from the STEP, bar the count of
through holes, so the density of these meshes decides nothing. The 3MF files
and led.stl, the one STL file that is committed, are RocketWright's (gold_meshes.py).
"""
import glob
import os
import sys

from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.StlAPI import StlAPI_Writer

import judge_part as j

# How far a triangle may lie from the true surface, mm, and how far two neighbours may turn, radians.
# The worst mesh this makes is 0.09 % off in volume (SolidCraft's worst was 0.24 %); the judge allows 0.1 %.
DEFLECTION_MM, TURN_RAD = 0.02, 0.15


def write_stl(shape, path, deflection=DEFLECTION_MM, turn=TURN_RAD):
    BRepMesh_IncrementalMesh(shape, deflection, False, turn, False)
    writer = StlAPI_Writer()
    writer.ASCIIMode = False
    if not writer.Write(shape, path):
        raise OSError("could not write " + path)


def make_all(folder):
    """The gold STL files, laid out in `folder` as their STEP files are under gold/lit-rocket/."""
    gold = os.path.dirname(j.METRICS)
    for step in sorted(glob.glob(os.path.join(gold, "**", "*.step"), recursive=True)):
        name = os.path.basename(step)[:-5]
        if name in ("led", "light-assembly-tube320"):  # tube320 never had a mesh
            continue
        path = os.path.join(folder, os.path.relpath(step, gold)[:-5] + ".stl")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        write_stl(j.read_step(step), path)
        yield step, path


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: judge.sh --coarsen <folder>")
    for step, path in make_all(sys.argv[1]):
        got = j.measure_mesh(j.read_stl(path))
        off = got["volume_mm3"] / j.measure_step(step)["volume_mm3"] - 1
        print("%-22s %7d bytes, %6d triangles, volume off by %+.3f %%"
              % (os.path.basename(step)[:-5], os.path.getsize(path), got["triangles"], off * 100))
