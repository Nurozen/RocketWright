#!/usr/bin/env python3
"""Three curved solids, each with a mesh the judge must pass and one it must fail on density alone.

None of the gold parts has a cone, a bend or a round rim, and a mesher can be right on flat and
cylindrical faces and lay a grid ten times too fine on these. All three are a profile turned about Z, so
the meshes are worked out here from the profile and share nothing with a CAD kernel. selftest.py makes the
files in its temporary folder.
"""
import math
import struct

import numpy as np
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepPrimAPI import BRepPrimAPI_MakeCone, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakeTorus
from OCP.TopAbs import TopAbs_EDGE
from OCP.TopoDS import TopoDS


def turned(profile, around, angle=2 * math.pi):
    """Triangles of the solid a profile makes: points (distance from Z, height), up the outside. Less than
    a whole turn takes a closed profile about its middle, and gets two flat ends."""
    whole = angle == 2 * math.pi
    r, z = np.array(profile, float).T
    a = angle * np.arange(around + 1) / around
    p = np.stack([np.outer(np.cos(a), r), np.outer(np.sin(a), r), np.tile(z, (around + 1, 1))], axis=2)
    if whole:
        p[-1] = p[0]
    n = len(profile) if not whole else len(profile) - 1
    out = []
    for i in range(around):
        for k in range(n):
            m = (k + 1) % len(profile)
            a, b, c, d = p[i, k], p[i + 1, k], p[i + 1, m], p[i, m]
            out += [(a, b, c), (a, c, d)]
    if not whole:
        for k in range(1, len(profile) - 1):
            out += [(p[0, 0], p[0, k], p[0, k + 1]), (p[-1, 0], p[-1, k + 1], p[-1, k])]
    out = np.array(out)
    # On the axis a side has no length.
    size = np.linalg.norm(np.cross(out[:, 1] - out[:, 0], out[:, 2] - out[:, 0]), axis=1)
    return out[size > 1e-9]


def write_stl(triangles, path):
    rec = np.zeros(len(triangles), dtype=np.dtype([("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")]))
    rec["v"] = triangles
    with open(path, "wb") as fh:
        fh.write(b"curved".ljust(80) + struct.pack("<I", len(rec)) + rec.tobytes())


def cone(rows):
    side = [(15 - 7 * k / rows, 40 * k / rows) for k in range(rows + 1)]
    return turned([(0, 0), *side, (0, 40)], 88)


def bend(around, along):
    # Corners a little outside the tube, so that the facets hold what it holds.
    r = 5 * math.sqrt(2 * math.pi / around / math.sin(2 * math.pi / around)) * (1 + (math.pi / 4 / along) ** 2 / 2)
    a = 2 * math.pi * np.arange(around) / around
    return turned(np.c_[12 + r * np.cos(a), r * np.sin(a)], along, math.pi / 2)


def round_rim(rows, around):
    a = np.pi / 2 * np.arange(rows + 1) / rows
    return turned([(0, 0), (15, 0), *zip(12 + 3 * np.cos(a), 37 + 3 * np.sin(a)), (0, 40)], around)


def shapes():
    """Name, the solid, a good mesh of it, what is wrong with the other, and the other."""
    can = BRepPrimAPI_MakeCylinder(15, 40).Shape()
    fillet = BRepFilletAPI_MakeFillet(can)
    import judge_part as j
    to_edge = getattr(TopoDS, "Edge_s", None) or TopoDS.Edge
    top = max(j.unique(can, TopAbs_EDGE), key=j.height_of)
    fillet.Add(3, to_edge(top))
    yield ("cone", BRepPrimAPI_MakeCone(15, 8, 40).Shape(), cone(1), "cut in 16 rows along its straight side", cone(16))
    yield ("bend", BRepPrimAPI_MakeTorus(12, 5, math.pi / 2).Shape(), bend(44, 22), "three times as fine each way", bend(120, 60))
    yield ("round-rim", fillet.Shape(), round_rim(8, 88), "with 15 rows on the round edge", round_rim(15, 104))
