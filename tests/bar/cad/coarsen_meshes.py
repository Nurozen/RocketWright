#!/usr/bin/env python3
"""Remake the gold STL files from the gold STEP files, coarse enough to commit. Run: judge.sh --coarsen

SolidCraft's own STL files came to 28 MB. The judge takes every number it compares with from the STEP,
bar the count of through holes, so the density of these meshes decides nothing. The 3MF files are
SolidCraft's, untouched, and so is led.stl, which is small already. Afterwards run
control/make_controls.py, which starts from these meshes, and judge.sh --metrics.
"""
import glob
import os

from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.StlAPI import StlAPI_Writer

import judge_part as j

# How far a triangle may lie from the true surface, mm, and how far two neighbours may turn, radians.
# The worst mesh this makes is 0.19 % off in volume (SolidCraft's worst was 0.24 %); the judge allows 0.5 %.
DEFLECTION_MM, TURN_RAD = 0.05, 0.25


def write_stl(shape, path):
    BRepMesh_IncrementalMesh(shape, DEFLECTION_MM, False, TURN_RAD, False)
    writer = StlAPI_Writer()
    writer.ASCIIMode = False
    if not writer.Write(shape, path):
        raise OSError("could not write " + path)


if __name__ == "__main__":
    for step in sorted(glob.glob(os.path.join(os.path.dirname(j.METRICS), "**", "*.step"), recursive=True)):
        name = os.path.basename(step)[:-5]
        if name in ("led", "light-assembly-tube320"):  # tube320 never had a mesh
            continue
        before = os.path.getsize(step[:-5] + ".stl")
        write_stl(j.read_step(step), step[:-5] + ".stl")
        got = j.measure_mesh(j.read_stl(step[:-5] + ".stl"))
        off = got["volume_mm3"] / j.measure_step(step)["volume_mm3"] - 1
        print("%-22s %8d -> %7d bytes, %6d triangles, volume off by %+.3f %%"
              % (name, before, os.path.getsize(step[:-5] + ".stl"), got["triangles"], off * 100))
