#!/usr/bin/env python3
"""Make the bad files that the judge must fail. README.md says what is wrong with each.

Run: ../judge.sh --controls <folder>. They are not committed: selftest.py makes them in a temporary folder.
"""
import math
import os
import struct
import sys

import numpy as np
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon, BRepBuilderAPI_NurbsConvert
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakePrism
from OCP.gp import gp_Ax2, gp_Dir, gp_Pnt, gp_Vec
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader, STEPControl_Writer

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
from coarsen_meshes import write_stl  # noqa: E402

if len(sys.argv) != 2:
    sys.exit("usage: judge.sh --controls <folder>")
OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
GOLD = os.path.join(HERE, "..", "gold", "lit-rocket")
SEAT = math.sqrt(19 ** 2 - 5.2 ** 2)


def rod(radius, start, axis, length, sides):
    """A cylinder, or a prism with that many sides whose corners lie on the cylinder."""
    ax = gp_Ax2(gp_Pnt(*start), gp_Dir(*axis))
    if not sides:
        return BRepPrimAPI_MakeCylinder(ax, radius, length).Shape()
    x, y = (np.array([d.X(), d.Y(), d.Z()]) for d in (ax.XDirection(), ax.YDirection()))
    poly = BRepBuilderAPI_MakePolygon()
    for a in np.arange(sides) * 2 * math.pi / sides:
        poly.Add(gp_Pnt(*(np.array(start) + radius * (math.cos(a) * x + math.sin(a) * y)).tolist()))
    poly.Close()
    return BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(poly.Wire()).Face(), gp_Vec(*[length * c for c in axis])).Shape()


def carrier(holes, sides=0, first_x=15):
    s = BRepAlgoAPI_Cut(rod(19, (0, 0, 0), (1, 0, 0), 280, sides), rod(17.5, (-1, 0, 0), (1, 0, 0), 282, sides)).Shape()
    for lo, hi in (((-1, -20, SEAT), (281, 20, 21)), ((-1, -21, -20), (281, -SEAT, 20)),
                   ((-1, -20, -21), (281, 20, -SEAT)), ((-1, SEAT, -20), (281, 21, 20))):
        s = BRepAlgoAPI_Cut(s, BRepPrimAPI_MakeBox(gp_Pnt(*lo), gp_Pnt(*hi)).Shape()).Shape()
    for i, axis in enumerate(((0, 0, 1), (0, -1, 0), (0, 0, -1), (0, 1, 0))[:holes]):
        s = BRepAlgoAPI_Cut(s, rod(3, (15 if i else first_x, 5 * axis[1], 5 * axis[2]), axis, 20, sides and 90)).Shape()
    return s


def read_gold(name):
    reader = STEPControl_Reader()
    reader.ReadFile(os.path.join(GOLD, name))
    reader.TransferRoots()
    return reader.OneShape()


def write_step(shape, name):
    w = STEPControl_Writer()
    w.Transfer(shape, STEPControl_AsIs)
    w.Write(os.path.join(OUT, name))


def edit_stl(source, name, change):
    raw = open(source, "rb").read()
    rec = np.frombuffer(raw, dtype=np.dtype([("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")]), offset=84).copy()
    rec = change(rec)
    with open(os.path.join(OUT, name), "wb") as fh:
        fh.write(b"control".ljust(80) + struct.pack("<I", len(rec)) + rec.tobytes())


def scaled(rec):
    rec["v"] *= 1.01
    return rec


def sliced(rec, step=10.0):
    """The same facets cut across every `step` mm along X: what a grid on the bore adds, and nothing else."""
    out = []
    for tri in rec["v"].astype(float):
        pieces = [tri]
        first, last = np.floor(tri[:, 0].min() / step) + 1, np.ceil(tri[:, 0].max() / step)
        for x in np.arange(first, last) * step:
            pieces = [part for piece in pieces for part in cut_at(piece, x)]
        out.extend((p[0], p[i], p[i + 1]) for p in pieces for i in range(1, len(p) - 1))
    new = np.zeros(len(out), dtype=rec.dtype)
    new["v"] = np.array(out)
    return new


def cut_at(ring, x):
    """A flat convex ring in two at the plane X = `x`; whole when the plane only touches it."""
    side = np.sign(np.round(ring[:, 0] - x, 6))
    if not (side.min() < 0 < side.max()):
        return [ring]
    low, high = [], []
    for i, a in enumerate(ring):
        b, k = ring[(i + 1) % len(ring)], (i + 1) % len(ring)
        if side[i] <= 0:
            low.append(a)
        if side[i] >= 0:
            high.append(a)
        if side[i] * side[k] < 0:
            # From the same end whichever triangle asks, so that both get the same point.
            p, q = sorted((a.tolist(), b.tolist()))
            t = (x - p[0]) / (q[0] - p[0])
            at = np.array([x] + [p[j] + t * (q[j] - p[j]) for j in (1, 2)])
            low.append(at)
            high.append(at)
    return [np.array(low), np.array(high)]


write_step(carrier(4, sides=180), "carrier-faceted.step")
whole = os.path.join(OUT, "gold-carrier.stl")
write_stl(read_gold("carrier.step"), whole)
edit_stl(whole, "carrier-gridded.stl", sliced)
os.remove(whole)
write_stl(read_gold("carrier.step"), os.path.join(OUT, "carrier-too-fine.stl"), 1e-3, 0.01)
sled = os.path.join(OUT, "gold-sled.stl")
write_stl(read_gold("sled.step"), sled)
edit_stl(sled, "sled-scaled-1.01.stl", scaled)
os.remove(sled)
missing = carrier(3)
write_step(missing, "carrier-missing-wire-hole.step")
write_stl(missing, os.path.join(OUT, "carrier-missing-wire-hole.stl"))
edit_stl(os.path.join(GOLD, "led.stl"), "led-missing-triangle.stl", lambda rec: np.delete(rec, len(rec) // 2))
write_step(BRepBuilderAPI_NurbsConvert(read_gold("led.step")).Shape(), "led-as-splines.step")
# Fill the gold sled's switch hole at X 6, then cut the same hole at X 10.
filled = ShapeUpgrade_UnifySameDomain(BRepAlgoAPI_Fuse(read_gold("sled.step"), rod(3.1, (6, 0, -3), (0, 0, 1), 3, 0)).Shape())
filled.Build()
write_step(BRepAlgoAPI_Cut(filled.Shape(), rod(3.1, (10, 0, -4), (0, 0, 1), 5, 0)).Shape(), "sled-switch-hole-moved.step")
write_step(carrier(4, first_x=20), "carrier-wire-hole-moved.step")
