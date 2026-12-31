#!/usr/bin/env python3
"""Four curved solids, each with a mesh the judge must pass and one it must fail on density alone.

None of the gold parts has a cone, a bend or a round rim, and a mesher can be right on flat and
cylindrical faces and lay a grid ten times too fine on these. The first three are a profile turned about Z, so
the meshes are worked out here from the profile and share nothing with a CAD kernel. The last is a square
drawn into a circle: its sides are twisted at the corners of the square and nearly flat between, so a mesh
that is as fine everywhere as it must be at the corners has twice the triangles it needs. selftest.py makes
the files in its temporary folder.
"""
import math
import struct

import numpy as np
from OCP.BRepAdaptor import BRepAdaptor_Surface
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeWire
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepPrimAPI import BRepPrimAPI_MakeCone, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakeTorus
from OCP.BRepOffsetAPI import BRepOffsetAPI_ThruSections
from OCP.GC import GC_MakeArcOfCircle
from OCP.gp import gp_Pnt
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE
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


QUARTERS = [math.pi / 4 + k * math.pi / 2 for k in range(5)]


def square_to_round():
    """From a square of 20 mm to a circle of 16 mm, 25 mm above it, by straight lines."""
    loft = BRepOffsetAPI_ThruSections(True, True)
    loft.CheckCompatibility(False)
    for r, z in ((10 * math.sqrt(2), 0), (8, 25)):
        def at(a):
            return gp_Pnt(r * math.cos(a), r * math.sin(a), z)
        wire = BRepBuilderAPI_MakeWire()
        for a, b in zip(QUARTERS, QUARTERS[1:]):
            along = (GC_MakeArcOfCircle(at(a), at((a + b) / 2), at(b)).Value(),) if z else (at(a), at(b))
            wire.Add(BRepBuilderAPI_MakeEdge(*along).Edge())
        loft.AddWire(wire.Wire())
    return loft.Shape()


def square_to_round_mesh(solid, cells):
    """One column of corners for each entry of `cells`, which says how many cells high it is; between two
    columns each triangle takes the way across that lies nearer to the side."""
    import judge_part as j
    to_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face
    sides = [BRepAdaptor_Surface(to_face(f)) for f in j.unique(solid, TopAbs_FACE)]
    sides = [s for s in sides if "Plane" not in str(s.GetType())]
    out, last = [], len(cells) - 1
    for s in sides:
        (u0, u1), (v0, v1) = (s.FirstUParameter(), s.LastUParameter()), (s.FirstVParameter(), s.LastVParameter())

        def raw(across, up):
            return np.array(j._xyz(s.Value(u0 + (u1 - u0) * across, v0 + (v1 - v0) * up)))
        # Which of the two runs up, and which way, is the kernel's choice.
        swap = abs(raw(1, 0)[2] - raw(0, 0)[2]) > 1
        turned_over = raw(0, 0)[2] > 1

        def at(across, up):
            up = 1 - up if turned_over else up
            return raw(up, across) if swap else raw(across, up)

        def off(p, q):
            mid = (np.array(p) + q) / 2
            n = np.cross(at(mid[0] + 1e-4, mid[1]) - at(mid[0] - 1e-4, mid[1]), at(mid[0], mid[1] + 1e-4) - at(mid[0], mid[1] - 1e-4))
            return abs((at(*p) + at(*q) - 2 * at(*mid)) @ n) / np.linalg.norm(n)
        columns = [[(k / last, i / n) for i in range(n + 1)] for k, n in enumerate(cells)]
        flat = []
        for left, right in zip(columns, columns[1:]):
            a, b = 0, 0
            while a < len(left) - 1 or b < len(right) - 1:
                if b == len(right) - 1 or (a < len(left) - 1 and off(left[a + 1], right[b]) <= off(left[a], right[b + 1])):
                    flat.append((left[a], right[b], left[a + 1]))
                    a += 1
                else:
                    flat.append((left[a], right[b], right[b + 1]))
                    b += 1
        corners = np.array([[at(*p) for p in t] for t in flat])
        first = corners[0]
        if np.cross(first[1] - first[0], first[2] - first[0]) @ (first[0] * (1, 1, 0)) < 0:
            corners = corners[:, ::-1]
        out += list(corners)
        for z, up in ((0, False), (25, True)):
            rim = [at(k / last, 1.0 if up else 0.0) for k in range(last + 1)]
            for p, q in zip(rim, rim[1:]):
                middle = np.array([0, 0, z])
                way = np.cross(p - middle, q - middle)[2] > 0
                out.append((middle, p, q) if way == up else (middle, q, p))
    # A corner that two sides share is the same number in both.
    return np.round(np.array(out), 6)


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
    solid = square_to_round()
    own = [7, 7, 7, 6, 5, 5, 4, 3, 3, 2, 2, 1]
    even = [7] * 31
    yield ("square-to-round", solid, square_to_round_mesh(solid, own + own[::-1]),
           "as fine between its corners as at them", square_to_round_mesh(solid, even))
