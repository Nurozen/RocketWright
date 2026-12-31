#!/usr/bin/env python3
"""Compare a produced CAD part with a gold part of the lit rocket.

  judge.sh --gold carrier --step part.step --stl part.stl [--threemf part.3mf]
  judge.sh --against part.step --stl part.stl [--threemf part.3mf]

Prints one line per check: PASS, FAIL, SKIPPED (a tool is missing) or INFO (nothing judged).
Exit status: 0 no check failed, 1 at least one failed, 2 the judge could not run.
Gold numbers come from gold/lit-rocket/metrics.json, or with --against from that STEP file: whether a
mesh is the solid it was made with, whatever the part. Run it through judge.sh, which supplies a
Python that has OpenCascade (OCP) and numpy.
"""
import argparse
import collections
import contextlib
import ctypes
import itertools
import json
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile

import numpy as np

# ---- Tolerances -------------------------------------------------------------------------------
# STEP volume, relative. Two kernels agree on the gold parts to better than 3e-6, so 0.05 % is
# wide for a correct part, yet a carrier that lacks one wire hole (0.056 % of its volume) fails.
STEP_VOLUME_REL = 0.0005
# Mesh volume, relative. Triangles cut the corners of round faces. A mesh within 0.02 mm of its solid
# keeps these parts to 0.07 %. Coarser ones are refused: the 3MF of the gold light-strip is 0.24 % off.
MESH_VOLUME_REL = 0.001
# STEP overall size, mm. An exact solid should match to about 1e-4; 0.02 mm absorbs different
# STEP tolerances and stays far below anything a printer or a fit in this design can notice.
STEP_SIZE_MM = 0.02
# Mesh overall size, mm. The chord error of a mesh at 0.05 mm, which is a quarter of a printed layer;
# a 1 % scale error moves every gold part's longest side by 0.16 mm or more.
MESH_SIZE_MM = 0.05
# Centre of mass relative to the middle of the bounding box, and distances between the bodies of
# an assembly, mm. Same basis as the two size limits. Catches a feature or a body of the right
# volume in the wrong place, which volume and size alone cannot see.
STEP_PLACE_MM = 0.02
MESH_PLACE_MM = 0.05
# Mesh density. A corner is idle when the mesh without it is the same shape to IDLE_MM: it lies inside a
# flat face, or on a straight line with flat facets on both sides. OpenCascade's meshes of the gold parts
# have none; a round bore laid out as a grid has nine in ten. The second limit is for corners that are
# not idle but far closer together than any tolerance asks for, as on a bend or a round edge laid out as a
# grid: `needed_triangles` works out from the exact faces about how many a mesh within NEEDED_MM needs.
# OpenCascade's meshes of the gold parts have 1.1 times that, RocketWright's of a cone, a bend and a round
# rim 1.1, 1.9 and 1.5, where grids it once laid on them had 7, 9 and 3 times. A twisted face passes when it is
# finest where it is twisted most: of a square drawn into a circle RocketWright's mesh has 1.7 times that, where
# the same spacing all over had 3.5, and OpenCascade's own mesh at NEEDED_MM has 7.
MAX_IDLE_SHARE = 0.1
IDLE_MM = 2e-4
NEEDED_MM = 0.02
MAX_OVER_NEEDED = 2.5
# Share of faces that may be B-spline surfaces. Every gold face is a plane or a cylinder, so the
# right number is 0; 5 % leaves room for an odd blend face without letting a converted model by.
MAX_BSPLINE_SHARE = 0.05
# Diameter of a round face, and distance between its axis and the gold one anywhere within the part,
# mm. Same basis as the two size limits. The centre of mass cannot do this job: moving the sled's
# switch hole by 4 mm shifts it by only 0.007 mm.
ROUND_FACE_MM = 0.02
# Two cylinder faces belong to one surface when axis and radius agree to this many mm (and 1e-6
# in direction). Gold files store about 1e-12; other writers round to 1e-6 or so.
SAME_CYLINDER_MM = 1e-4
# Seconds before a slicer or OpenSCAD run counts as failed. The largest gold file needs about 10.
TOOL_TIMEOUT_S = 180

HERE = os.path.dirname(os.path.abspath(__file__))
METRICS = os.path.join(HERE, "gold", "lit-rocket", "metrics.json")
SLICER = os.environ.get("SLICER", "/Applications/Snapmaker Orca.app/Contents/MacOS/Snapmaker_Orca")
OPENSCAD = os.environ.get("OPENSCAD", "/opt/homebrew/bin/openscad")


# ---- STEP, read with OpenCascade --------------------------------------------------------------
@contextlib.contextmanager
def quiet():
    """OpenCascade prints transfer statistics from C++; keep them out of the report."""
    sys.stdout.flush()
    saved, null = os.dup(1), os.open(os.devnull, os.O_WRONLY)
    os.dup2(null, 1)
    try:
        yield
    finally:
        ctypes.CDLL(None).fflush(None)
        os.dup2(saved, 1)
        os.close(saved)
        os.close(null)


def read_step(path):
    from OCP.IFSelect import IFSelect_RetDone
    from OCP.STEPControl import STEPControl_Reader
    with quiet():
        reader = STEPControl_Reader()
        if reader.ReadFile(path) != IFSelect_RetDone or reader.TransferRoots() < 1:
            raise ValueError("OpenCascade cannot read it as STEP")
        return reader.OneShape()


def shape_map():
    try:  # OCP 7.x
        from OCP.TopTools import TopTools_IndexedMapOfShape as ShapeMap
    except ImportError:  # OCP 8.x
        from OCP.collections import IndexedMap_TopoDS_Shape_TopTools_ShapeMapHasher as ShapeMap
    return ShapeMap()


def unique(shape, kind):
    from OCP.TopExp import TopExp
    m = shape_map()
    TopExp.MapShapes_s(shape, kind, m)
    return [m.FindKey(i) for i in range(1, m.Extent() + 1)]


def height_of(shape):
    """The Z of the middle of its box."""
    from OCP.Bnd import Bnd_Box
    from OCP.BRepBndLib import BRepBndLib
    box = Bnd_Box()
    BRepBndLib.AddOptimal_s(shape, box, False, False)
    return (box.CornerMin().Z() + box.CornerMax().Z()) / 2


def measure_step(path):
    return measure_shape(read_step(path))


def measure_shape(shape):
    from OCP.Bnd import Bnd_Box
    from OCP.BRep import BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.BRepBndLib import BRepBndLib
    from OCP.BRepCheck import BRepCheck_Analyzer
    from OCP.BRepGProp import BRepGProp
    from OCP.GProp import GProp_GProps
    from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_SOLID
    from OCP.TopExp import TopExp, TopExp_Explorer
    from OCP.TopoDS import TopoDS
    to_edge = getattr(TopoDS, "Edge_s", None) or TopoDS.Edge
    to_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face

    def mass(shape):
        # Adaptive integration; the default fixed-order routine reads the gold carrier 2e-6 low.
        g = GProp_GProps()
        BRepGProp.VolumePropertiesGK_s(shape, g, 1e-9, False, True, True, False, False)
        c = g.CentreOfMass()
        return g.Mass(), [c.X(), c.Y(), c.Z()]

    with quiet():
        solids = unique(shape, TopAbs_SOLID)
        faces = unique(shape, TopAbs_FACE)
        edges, uses, loose, cylinders = shape_map(), collections.Counter(), 0, 0
        for f in faces:
            ex = TopExp_Explorer(f, TopAbs_EDGE)
            while ex.More():
                uses[edges.Add(ex.Current())] += 1
                ex.Next()
        real = {i: n for i, n in uses.items() if not BRep_Tool.Degenerated_s(to_edge(edges.FindKey(i)))}

        census = collections.Counter()
        in_solids = shape_map()
        for s in solids:
            TopExp.MapShapes_s(s, TopAbs_FACE, in_solids)
            cylinders += _cylinder_surfaces(unique(s, TopAbs_FACE), TopAbs_EDGE,
                                            lambda f: BRepAdaptor_Surface(to_face(f)), edges)
        for f in faces:
            loose += not in_solids.Contains(f)
            census[str(BRepAdaptor_Surface(to_face(f)).GetType()).split("GeomAbs_")[-1].split(":")[0].rstrip(">")] += 1

        bodies = [dict(zip(("volume_mm3", "centre_of_mass_mm"), mass(s))) for s in solids]
        valid = [BRepCheck_Analyzer(s).IsValid() for s in solids]
        box = Bnd_Box()
        BRepBndLib.AddOptimal_s(shape, box, False, False)
        if not solids or box.IsVoid():
            raise ValueError("no solid in the file")
        lo, hi = box.CornerMin(), box.CornerMax()
        middle = np.array([lo.X() + hi.X(), lo.Y() + hi.Y(), lo.Z() + hi.Z()]) / 2
        reach = np.linalg.norm([hi.X() - lo.X(), hi.Y() - lo.Y(), hi.Z() - lo.Z()]) / 2
        surfaces = [BRepAdaptor_Surface(to_face(f)) for f in faces]
        cones = _count(surfaces, "Cone", lambda s: (s.Cone().Apex(), s.Cone().Axis().Direction(), [abs(s.Cone().SemiAngle())]))
        tori = _count(surfaces, "Torus", lambda s: (s.Torus().Location(), s.Torus().Axis().Direction(),
                                                    [s.Torus().MajorRadius(), s.Torus().MinorRadius()]))
        round_faces = _distinct_cylinders(surfaces, middle, reach)
    volume = sum(b["volume_mm3"] for b in bodies)
    return {
        "volume_mm3": volume,
        "bbox_min_mm": [lo.X(), lo.Y(), lo.Z()],
        "bbox_max_mm": [hi.X(), hi.Y(), hi.Z()],
        "centre_of_mass_mm": [sum(b["volume_mm3"] * b["centre_of_mass_mm"][i] for b in bodies) / volume
                              for i in range(3)],
        "body_count": len(solids),
        "bodies": bodies,
        "invalid_bodies": valid.count(False),
        "faces_outside_solids": loose,
        "free_edges": sum(n == 1 for n in real.values()),
        "edges_used_over_twice": sum(n > 2 for n in real.values()),
        "face_count": len(faces),
        "surface_census": dict(sorted(census.items())),
        "cylindrical_surfaces": cylinders,
        "conical_surfaces": cones,
        "toroidal_surfaces": tori,
        "round_faces": round_faces,
        "needed_triangles": needed_triangles(shape),
    }


def needed_triangles(shape):
    """About how many triangles a mesh of the shape needs to be within NEEDED_MM of it and to hold its
    volume to MESH_VOLUME_REL.

    A face has a triangle for each side of its outline and two for each corner inside. A side is as long
    as the edge's curvature allows, sqrt(8 h / k); round an axis there are at least 81 of them, which is
    where a polygon has 0.1 % less than its circle. Corners inside are needed only where a face curves
    both ways: one for each of the cells those lengths make.
    """
    from OCP.BRep import BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Surface
    from OCP.BRepLProp import BRepLProp_CLProps, BRepLProp_SLProps
    from OCP.BRepMesh import BRepMesh_IncrementalMesh
    from OCP.BRepTools import BRepTools
    from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS
    to_edge = getattr(TopoDS, "Edge_s", None) or TopoDS.Edge
    to_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face
    round_turn = math.ceil(math.pi * math.sqrt(2 / 3 / MESH_VOLUME_REL))
    needed, known = 0, {}

    def sides(edge):
        c = BRepAdaptor_Curve(edge)
        a, b = c.FirstParameter(), c.LastParameter()
        turn = steps = 0
        for i in range(64):
            at = BRepLProp_CLProps(c, a + (b - a) * (i + 0.5) / 64, 2, 1e-9)
            length = at.D1().Magnitude() * (b - a) / 64
            k = at.Curvature() if at.IsTangentDefined() else 0
            turn += k * length
            steps += math.sqrt(k / 8 / NEEDED_MM) * length
        return max(1, math.ceil(max(steps, turn / 2 / math.pi * round_turn) - 1e-6))

    BRepTools.Clean_s(shape)
    BRepMesh_IncrementalMesh(shape, 0.1, False, 0.3, False)
    for face in map(to_face, unique(shape, TopAbs_FACE)):
        ex = TopExp_Explorer(face, TopAbs_EDGE)
        while ex.More():
            edge = to_edge(ex.Current())
            # A seam is one side of the face twice, and is not there in the mesh.
            if not BRep_Tool.Degenerated_s(edge) and not BRep_Tool.IsClosed_s(edge, face):
                if hash(edge) not in known:
                    known[hash(edge)] = sides(edge)
                needed += known[hash(edge)]
            ex.Next()
        surface = BRepAdaptor_Surface(face)
        mesh = BRep_Tool.Triangulation_s(face, TopLoc_Location())
        if mesh is None or any(k in str(surface.GetType()) for k in ("Plane", "Cylinder", "Cone")):
            continue
        for t in range(1, mesh.NbTriangles() + 1):
            n = mesh.Triangle(t).Get()
            n = [int(i) for i in n[-3:]]
            uv = [mesh.UVNode(i) for i in n]
            p = [_xyz(mesh.Node(i)) for i in n]
            at = BRepLProp_SLProps(surface, sum(q.X() for q in uv) / 3, sum(q.Y() for q in uv) / 3, 2, 1e-9)
            if at.IsCurvatureDefined():
                area = np.linalg.norm(np.cross(p[1] - p[0], p[2] - p[0])) / 2
                needed += 2 * area * math.sqrt(abs(at.GaussianCurvature())) / 8 / NEEDED_MM
    BRepTools.Clean_s(shape)
    return round(needed)


def _xyz(p):
    return np.array([p.X(), p.Y(), p.Z()])


def _count(surfaces, kind, facts):
    """Distinct surfaces of a kind: faces cut from one and the same surface count once."""
    seen = []
    for point, d, sizes in (facts(s) for s in surfaces if kind in str(s.GetType())):
        v, d = np.r_[_xyz(point), sizes], _xyz(d)
        if not any(np.abs(v - w).max() < SAME_CYLINDER_MM and np.linalg.norm(np.cross(d, e)) < 1e-6 for w, e in seen):
            seen.append((v, d))
    return len(seen)


def _distinct_cylinders(surfaces, middle, reach):
    """Each diameter and axis once, however many faces share it. The point given for an axis is the
    one nearest the middle of the bounding box, so it does not depend on how a kernel stores it."""
    seen = []
    for s in surfaces:
        if "Cylinder" not in str(s.GetType()):
            continue
        axis, d = s.Cylinder().Axis(), _xyz(s.Cylinder().Axis().Direction())
        p = _xyz(axis.Location())
        p = p + np.dot(middle - p, d) * d
        if d[np.abs(d).argmax()] < 0:
            d = -d
        one = {"diameter_mm": 2 * s.Cylinder().Radius(), "axis_point_mm": p.tolist(), "axis_direction": d.tolist()}
        if not seen or cylinder_gaps([one], seen, reach).min() > SAME_CYLINDER_MM:
            seen.append(one)
    return sorted(seen, key=lambda c: (-c["diameter_mm"], [round(x, 3) + 0.0 for x in c["axis_point_mm"]]))


def cylinder_gaps(a, b, reach):
    """Matrix of how far each cylinder of `a` is from each of `b`, mm: the larger of the difference in
    diameter and the distance between the axes, taken `reach` to either side of a's axis point."""
    p, d, r = _arrays(a)
    q, e, t = _arrays(b)
    gaps = np.abs(r[:, None] - t[None])
    for end in (p + reach * d, p - reach * d):
        w = end[:, None] - q[None]
        gaps = np.maximum(gaps, np.linalg.norm(w - (w * e[None]).sum(axis=2, keepdims=True) * e[None], axis=2))
    return gaps


def _arrays(cylinders):
    return (np.array([c["axis_point_mm"] for c in cylinders]).reshape(-1, 3),
            np.array([c["axis_direction"] for c in cylinders]).reshape(-1, 3),
            np.array([c["diameter_mm"] for c in cylinders]))


def _cylinder_surfaces(faces, edge_kind, adaptor, edge_map):
    """Cylindrical surfaces of one solid, counting touching faces on one cylinder once.

    Kernels disagree on how many faces a round surface is cut into (SolidCraft writes each sled
    rail as two half faces, others write one), so a plain face count would fail a correct part.
    """
    cyl = []
    for f in faces:
        s = adaptor(f)
        if str(s.GetType()).find("Cylinder") < 0:
            continue
        c = s.Cylinder()
        p, d = c.Axis().Location(), c.Axis().Direction()
        cyl.append((np.array([p.X(), p.Y(), p.Z()]), np.array([d.X(), d.Y(), d.Z()]), c.Radius(),
                    {edge_map.FindIndex(e) for e in unique(f, edge_kind)}))
    parent = list(range(len(cyl)))

    def root(i):
        while parent[i] != i:
            i = parent[i]
        return i
    for i, j in itertools.combinations(range(len(cyl)), 2):
        (p, d, r, e), (q, u, t, g) = cyl[i], cyl[j]
        if (e & g and abs(r - t) < SAME_CYLINDER_MM and np.linalg.norm(np.cross(d, u)) < 1e-6
                and np.linalg.norm(np.cross(q - p, d)) < SAME_CYLINDER_MM):
            parent[root(i)] = root(j)
    return sum(parent[i] == i for i in range(len(cyl)))


# ---- Meshes, read directly --------------------------------------------------------------------
def read_stl(path):
    raw = open(path, "rb").read()
    if len(raw) >= 84 and len(raw) == 84 + 50 * struct.unpack("<I", raw[80:84])[0]:
        rec = np.frombuffer(raw, dtype=np.dtype([("n", "<f4", 3), ("v", "<f4", (3, 3)), ("a", "<u2")]), offset=84)
        return [rec["v"].astype(float)]
    v = re.findall(rb"vertex\s+(\S+)\s+(\S+)\s+(\S+)", raw)
    if not v or len(v) % 3:
        raise ValueError("neither a binary nor an ASCII STL (or it is cut short)")
    return [np.array(v, dtype=np.float32).astype(float).reshape(-1, 3, 3)]


def read_3mf(path):
    """One triangle array per placed mesh, in millimetres."""
    with zipfile.ZipFile(path) as z:
        rels = ET.fromstring(z.read("_rels/.rels"))
        name = next(r.get("Target") for r in rels if r.get("Type", "").endswith("/3dmodel"))
        model = ET.fromstring(z.read(name.lstrip("/")))
    ns = "{http://schemas.microsoft.com/3dmanufacturing/core/2015/02}"
    unit = {"micron": .001, "millimeter": 1, "centimeter": 10, "inch": 25.4, "foot": 304.8, "meter": 1000}[
        model.get("unit", "millimeter")]
    objects = {o.get("id"): o for o in model.iter(ns + "object")}

    def matrix(e):
        t = [float(x) for x in e.get("transform", "1 0 0 0 1 0 0 0 1 0 0 0").split()]
        m = np.eye(4)
        m[:, :3] = np.array(t).reshape(4, 3)
        return m  # row vectors: p' = [p 1] m

    def place(oid, m):
        o = objects[oid]
        mesh = o.find(ns + "mesh")
        if mesh is not None:
            p = np.array([[float(v.get(k)) for k in "xyz"] for v in mesh.iter(ns + "vertex")])
            t = np.array([[int(v.get(k)) for k in ("v1", "v2", "v3")] for v in mesh.iter(ns + "triangle")])
            yield ((np.c_[p, np.ones(len(p))] @ m)[:, :3] * unit)[t]
        for c in o.iter(ns + "component"):
            yield from place(c.get("objectid"), matrix(c) @ m)
    found = [tri for item in model.iter(ns + "item") for tri in place(item.get("objectid"), matrix(item))]
    if not found:
        raise ValueError("the 3MF builds no mesh")
    return found


def measure_mesh(parts):
    """Facts about a list of triangle arrays; vertices are joined only inside each array."""
    bodies, open_edges, crowded, degenerate, handles, total = [], 0, 0, 0, 0, 0
    for tri in parts:
        total += len(tri)
        pts, idx = np.unique(tri.reshape(-1, 3) + 0.0, axis=0, return_inverse=True)
        t = idx.reshape(-1, 3)
        flat = (t[:, 0] == t[:, 1]) | (t[:, 1] == t[:, 2]) | (t[:, 0] == t[:, 2])
        degenerate += int(flat.sum())
        t = t[~flat]
        e = np.concatenate([t[:, [0, 1]], t[:, [1, 2]], t[:, [2, 0]]])
        und, where = np.unique(np.sort(e, axis=1), axis=0, return_inverse=True)
        balance = np.bincount(where.ravel(), weights=np.where(e[:, 0] < e[:, 1], 1, -1))
        count = np.bincount(where.ravel())
        open_edges += int((balance != 0).sum())
        crowded += int((count > 2).sum())
        # connected pieces
        parent = list(range(len(pts)))

        def root(i):
            while parent[i] != i:
                parent[i] = parent[parent[i]]
                i = parent[i]
            return i
        for a, b in und.tolist():
            a, b = root(a), root(b)
            if a != b:
                parent[a] = b
        label = np.array([root(i) for i in t[:, 0].tolist()])
        used = len(np.unique(t))
        names = np.unique(label)
        handles += len(names) - (used - len(und) + len(t)) / 2
        p = pts[t]
        origin = pts.mean(axis=0)
        q = p - origin
        vol = np.einsum("ij,ij->i", q[:, 0], np.cross(q[:, 1], q[:, 2])) / 6
        for n in names:
            m = label == n
            v = vol[m].sum()
            c = (vol[m, None] * q[m].sum(axis=1) / 4).sum(axis=0) / v + origin if v else origin
            bodies.append((float(v), c))
    solid = [b for b in bodies if b[0] > 0]  # a piece with negative volume is a hollow, not a body
    volume = sum(b[0] for b in bodies)
    everything = np.concatenate(parts).reshape(-1, 3)
    return {
        "triangles": total,
        "volume_mm3": volume,
        "bbox_min_mm": everything.min(axis=0).tolist(),
        "bbox_max_mm": everything.max(axis=0).tolist(),
        "centre_of_mass_mm": (sum(b[0] * b[1] for b in bodies) / volume).tolist() if volume else [0, 0, 0],
        "body_count": len(solid),
        "bodies": [{"volume_mm3": v, "centre_of_mass_mm": c.tolist()} for v, c in solid],
        "open_edges": open_edges,
        "edges_used_over_twice": crowded,
        "degenerate_triangles": degenerate,
        "through_holes": handles,
    }


# ---- Outside readers --------------------------------------------------------------------------
def run_tool(args):
    if os.path.exists("/usr/bin/sandbox-exec"):  # the slicer opens a crash-reporting session: keep it offline
        args = ["/usr/bin/sandbox-exec", "-p", "(version 1)(allow default)(deny network*)", *args]
    try:
        r = subprocess.run(args, capture_output=True, text=True, errors="replace", timeout=TOOL_TIMEOUT_S)
        return r.returncode, r.stdout + r.stderr
    except subprocess.TimeoutExpired:
        return None, "timed out after %d s" % TOOL_TIMEOUT_S


def slicer_check(path):
    """(True/False/None, text). None means skipped."""
    if not os.access(SLICER, os.X_OK):
        return None, "slicer not found at %s (set SLICER)" % SLICER
    code, out = run_tool([SLICER, "--info", path])
    facts = re.findall(r"^\s*(\w+)\s*=\s*(.+?)\s*$", out, re.M)
    manifold = [v for k, v in facts if k == "manifold"]
    trouble = ["%s = %s" % (k, v) for k, v in facts
               if k in ("open_edges", "degenerate_facets", "edges_fixed", "facets_removed", "facets_reversed",
                        "facets_added", "backwards_edges") and v != "0"]
    if code != 0 or not manifold:
        return False, "slicer could not read it (exit %s)" % code
    ok = all(v == "yes" for v in manifold) and not trouble
    return ok, "slicer: manifold = %s%s" % (", ".join(manifold), "; " + "; ".join(trouble) if trouble else ", no repairs")


def openscad_check(path):
    if not shutil.which(OPENSCAD):
        return None, "OpenSCAD not found at %s (set OPENSCAD)" % OPENSCAD
    with tempfile.TemporaryDirectory() as tmp:
        scad = os.path.join(tmp, "in.scad")
        with open(scad, "w") as fh:
            # The cube is far away: it forces a real boolean, which refuses a mesh that is not closed.
            fh.write("union() { import(%s); translate([5000, 0, 0]) cube(1); }\n" % json.dumps(path))
        code, out = run_tool([OPENSCAD, "--backend=manifold", "--summary", "all", "-o", os.path.join(tmp, "o.off"), scad])
    bad = [l.strip() for l in out.splitlines() if re.match(r"\s*(ERROR|WARNING|Status:\s+(?!NoError)\S)", l)]
    if code != 0 or bad:
        return False, "OpenSCAD: %s" % (bad[0] if bad else "exit %s" % code)
    return True, "OpenSCAD: boolean on the mesh ran with no warning"


# ---- Checks -----------------------------------------------------------------------------------
class Report:
    def __init__(self):
        self.failed = 0

    def line(self, verdict, kind, check, text):
        self.failed += verdict == "FAIL"
        print("%-7s %-4s %-12s %s" % (verdict, kind, check, text), flush=True)

    def check(self, ok, kind, check, text):
        self.line("SKIPPED" if ok is None else "PASS" if ok else "FAIL", kind, check, text)


def size_of(m):
    return [b - a for a, b in zip(m["bbox_min_mm"], m["bbox_max_mm"])]


def offset_of(m):
    return [c - (a + b) / 2 for a, b, c in zip(m["bbox_min_mm"], m["bbox_max_mm"], m["centre_of_mass_mm"])]


def fmt(v, n=3):
    return " x ".join("%.*f" % (n, x) for x in v)


def common_checks(rep, kind, got, gold, vol_rel, size_mm, place_mm):
    rep.check(got["body_count"] == gold["body_count"], kind, "bodies",
              "%d, gold %d" % (got["body_count"], gold["body_count"]))
    rel = got["volume_mm3"] / gold["volume_mm3"] - 1
    rep.check(abs(rel) <= vol_rel, kind, "volume", "%.3f mm3, gold %.3f, off by %+.4f %% (limit %.2f %%)"
              % (got["volume_mm3"], gold["volume_mm3"], rel * 100, vol_rel * 100))

    have, want = size_of(got), size_of(gold)
    worst = max(abs(a - b) for a, b in zip(sorted(have), sorted(want)))
    rep.check(worst <= size_mm, kind, "size", "%s mm, gold %s, worst side off by %.4f mm (limit %s)"
              % (fmt(have), fmt(want), worst, size_mm))
    if worst > size_mm:
        rep.line("INFO", kind, "orientation", "not determined, the sizes differ")
        rep.line("INFO", kind, "placement", "not judged, the sizes differ")
        return

    # Which produced axis lies along which gold axis: sizes first, then the centre of mass.
    o, w = offset_of(got), offset_of(gold)
    fits = [p for p in itertools.permutations(range(3)) if all(abs(have[p[i]] - want[i]) <= size_mm for i in range(3))]
    miss = {p: max(abs(abs(o[p[i]]) - abs(w[i])) for i in range(3)) for p in fits}
    best = min(fits, key=lambda p: (round(miss[p], 3), p))
    words = []
    for i, p in enumerate(best):
        sign = "" if abs(w[i]) <= place_mm else "+" if o[p] * w[i] > 0 else "-"
        words.append("gold %s = produced %s%s" % ("XYZ"[i], sign, "XYZ"[p]))
    note = "" if len(fits) == 1 else " (one of %d that fit equal sides)" % len(fits)
    rep.line("INFO", kind, "orientation", ("same as gold" if best == (0, 1, 2) and not any("-" in x for x in words)
                                           else ", ".join(words)) + note)
    rep.check(miss[best] <= place_mm, kind, "placement",
              "centre of mass %s mm from the middle of the box, gold %s, off by %.4f mm (limit %s)"
              % (fmt([o[p] for p in best]), fmt(w), miss[best], place_mm))
    if gold["body_count"] > 1 and got["body_count"] == gold["body_count"]:
        def spread(m):
            c = [np.array(b["centre_of_mass_mm"]) for b in m["bodies"]]
            return sorted(float(np.linalg.norm(a - b)) for a, b in itertools.combinations(c, 2))
        vols = [sorted(b["volume_mm3"] for b in m["bodies"]) for m in (got, gold)]
        rel = max(abs(a / b - 1) for a, b in zip(*vols))
        gap = max(abs(a - b) for a, b in zip(spread(got), spread(gold)))
        rep.check(rel <= vol_rel and gap <= place_mm, kind, "each body",
                  "worst body volume off by %.4f %% (limit %.2f %%), worst distance between two bodies off by %.4f mm (limit %s)"
                  % (rel * 100, vol_rel * 100, gap, place_mm))


def middle_of(m):
    return (np.array(m["bbox_min_mm"]) + m["bbox_max_mm"]) / 2


def turned(cylinders, turn, middle):
    """The cylinders as seen in gold's frame, measured from the middle of the bounding box."""
    return [{**c, "axis_point_mm": turn @ (np.array(c["axis_point_mm"]) - middle),
             "axis_direction": turn @ np.array(c["axis_direction"])} for c in cylinders]


def turns(got, gold):
    """Every rotation that lays the produced box on the gold box: the quarter turns, and, where two
    sides are equal, any turn about the third that brings a round face onto a gold one of its
    diameter (an assembly inside a clear tube may be clocked at any angle). When some of them also
    bring the centre of mass to the gold place, only those."""
    have, want = size_of(got), size_of(gold)
    quarter = []
    for p in itertools.permutations(range(3)):
        for signs in itertools.product((1, -1), repeat=3):
            m = np.zeros((3, 3))
            m[range(3), p] = signs
            if np.linalg.det(m) > 0 and all(abs(have[p[i]] - want[i]) <= STEP_SIZE_MM for i in range(3)):
                quarter.append(m)
    found = list(quarter)
    target = turned(gold["round_faces"], np.eye(3), middle_of(gold))
    for k in range(3):
        i, j = (k + 1) % 3, (k + 2) % 3
        if abs(want[i] - want[j]) > STEP_SIZE_MM:
            continue

        def angles(c):  # where the axis lies round side k; an axis square to k has no sense, so both ways
            v, d = c["axis_point_mm"], c["axis_direction"]
            if abs(d[k]) < 0.5:
                a = np.arctan2(d[j], d[i])
                return [a, a + np.pi]
            return [np.arctan2(v[j], v[i])] if np.hypot(v[i], v[j]) > ROUND_FACE_MM else []
        mark = next((c for c in target if angles(c)), None)
        for m in quarter if mark else ():
            near = [c for c in turned(got["round_faces"], m, middle_of(got))
                    if abs(c["diameter_mm"] - mark["diameter_mm"]) <= ROUND_FACE_MM]
            for a in {round(float((angles(mark)[0] - b) % (2 * np.pi)), 9) for c in near for b in angles(c)}:
                r = np.eye(3)
                r[i, i], r[i, j], r[j, i], r[j, j] = np.cos(a), -np.sin(a), np.sin(a), np.cos(a)
                found.append(r @ m)
    o, w = np.array(offset_of(got)), np.array(offset_of(gold))
    return [m for m in found if np.abs(m @ o - w).max() <= STEP_PLACE_MM] or found


def round_axes_check(rep, got, gold):
    """Both parts must have the same set of round faces. Returns the turn from the produced frame to
    gold's that matches most of them, or None when the sizes differ."""
    want = turned(gold["round_faces"], np.eye(3), middle_of(gold))
    reach, best = np.linalg.norm(size_of(gold)) / 2, None
    for turn in turns(got, gold):
        have = turned(got["round_faces"], turn, middle_of(got))
        gaps = cylinder_gaps(want, have, reach)
        missing = [c for c, g in zip(want, gaps) if not (g <= ROUND_FACE_MM).any()]
        extra = [c for c, g in zip(have, gaps.T) if not (g <= ROUND_FACE_MM).any()]
        if best is None or len(missing) + len(extra) < len(best[1]) + len(best[2]):
            best = turn, missing, extra
    if best is None:
        rep.line("INFO", "step", "round axes", "not judged, the sizes differ")
        return None
    turn, missing, extra = best

    def names(cylinders):
        spots = ["%.4g mm along %s through %s" % (
            c["diameter_mm"], "(%s)" % fmt(c["axis_direction"], 2) if np.abs(c["axis_direction"]).max() < 1 - 1e-6
            else "XYZ"[np.abs(c["axis_direction"]).argmax()],
            "(%s)" % ", ".join("%.3f" % (x + 0.0) for x in np.round(c["axis_point_mm"] + middle_of(gold), 3)))
            for c in cylinders]
        return "; ".join(spots[:3]) + (" and %d more" % (len(spots) - 3) if len(spots) > 3 else "")
    text = "%d distinct round faces, gold %d, each within %s mm" % (len(got["round_faces"]), len(want), ROUND_FACE_MM)
    if missing or extra:
        text = "%d distinct round faces, gold %d (limit %s mm, places in gold's frame)" % (
            len(got["round_faces"]), len(want), ROUND_FACE_MM)
        text += "".join("; %s: %s" % (word, names(c)) for word, c in (("missing", missing), ("extra", extra)) if c)
    rep.check(not (missing or extra), "step", "round axes", text)
    return turn


def judge_step(rep, path, gold):
    """Returns what was measured and the turn from the produced frame to gold's (either may be None)."""
    try:
        got = measure_step(path)
    except (ValueError, OSError) as e:
        rep.line("FAIL", "step", "readable", "%s: %s" % (path, e))
        return None, None
    solid_check(rep, got)
    common_checks(rep, "step", got, gold["step"], STEP_VOLUME_REL, STEP_SIZE_MM, STEP_PLACE_MM)
    need, census = gold["step"]["cylindrical_surfaces"], got["surface_census"]
    rep.check(got["cylindrical_surfaces"] >= need, "step", "round faces",
              "%d exact cylindrical surfaces, gold %d; faces by type: %s"
              % (got["cylindrical_surfaces"], need, ", ".join("%s %d" % kv for kv in census.items())))
    turn = round_axes_check(rep, got, gold["step"])
    spline_check(rep, got)
    return got, turn


def solid_check(rep, got, kind="step"):
    solid = not (got["invalid_bodies"] or got["free_edges"] or got["edges_used_over_twice"] or got["faces_outside_solids"])
    rep.check(solid, kind, "valid solid", "%d invalid bodies, %d free edges, %d edges used by over two faces, %d faces outside a solid"
              % (got["invalid_bodies"], got["free_edges"], got["edges_used_over_twice"], got["faces_outside_solids"]))


def spline_check(rep, got, kind="step"):
    spline = got["surface_census"].get("BSplineSurface", 0) + got["surface_census"].get("BezierSurface", 0)
    rep.check(spline <= MAX_BSPLINE_SHARE * got["face_count"], kind, "b-splines",
              "%d of %d faces (limit %.0f %%)" % (spline, got["face_count"], MAX_BSPLINE_SHARE * 100))


def flat(points):
    """Whether the points lie in one plane through the origin, to IDLE_MM."""
    return len(points) < 3 or np.linalg.svd(points, compute_uv=False)[-1] <= IDLE_MM


def is_idle(ring):
    """Whether a corner can go. `ring` has its neighbours in order, measured from it."""
    if flat(ring):
        return True
    way = ring / np.linalg.norm(ring, axis=1)[:, None]
    for a, b in np.argwhere(np.triu(way @ way.T < -0.99)):
        off = np.linalg.norm(np.cross(ring[a], ring[b])) / np.linalg.norm(ring[a] - ring[b])
        if off <= IDLE_MM and flat(ring[a:b + 1]) and flat(np.concatenate([ring[b:], ring[:a + 1]])):
            return True
    return False


def idle_corners(parts):
    """How many corners of the mesh are idle, and how many it has."""
    idle = total = 0
    for tri in parts:
        pts, idx = np.unique(tri.reshape(-1, 3) + 0.0, axis=0, return_inverse=True)
        after = [{} for _ in pts]  # for each corner: neighbour -> the next one round
        for a, b, c in idx.reshape(-1, 3).tolist():
            if a != b and b != c and c != a:
                after[a][b], after[b][c], after[c][a] = c, a, b
        for v, nexts in enumerate(after):
            total += bool(nexts)
            ring = list(nexts)[:1]
            while ring and len(ring) < len(nexts):
                ring.append(nexts.get(ring[-1], ring[0]))
            # A ring that does not go once round is a fault of the mesh, which `manifold` reports.
            if ring and len(set(ring)) == len(nexts) and nexts.get(ring[-1]) == ring[0]:
                idle += bool(is_idle(pts[ring] - pts[v]))
    return idle, total


def density_check(rep, kind, parts, triangles, needed):
    idle, corners = idle_corners(parts)
    most = round(MAX_OVER_NEEDED * needed)
    rep.check(idle <= MAX_IDLE_SHARE * corners and triangles <= most, kind, "density",
              "%d of %d corners add nothing to the shape, %.1f %% (limit %.0f %%); %d triangles, about %d needed (limit %d)"
              % (idle, corners, 100 * idle / max(corners, 1), MAX_IDLE_SHARE * 100, triangles, needed, most))


def judge_mesh(rep, kind, path, gold):
    try:
        parts = (read_stl if kind == "stl" else read_3mf)(path)
        got = measure_mesh(parts)
    except (ValueError, OSError, KeyError, StopIteration, zipfile.BadZipFile, ET.ParseError) as e:
        rep.line("FAIL", kind, "readable", "%s: %s" % (path, e))
        return
    # Exact volume, size and placement come from the gold STEP: a finer mesh than gold must pass too.
    rep.check(not (got["open_edges"] or got["edges_used_over_twice"]), kind, "manifold",
              "%d triangles, %d open edges, %d edges used over twice, %d degenerate triangles"
              % (got["triangles"], got["open_edges"], got["edges_used_over_twice"], got["degenerate_triangles"]))
    common_checks(rep, kind, got, gold["step"], MESH_VOLUME_REL, MESH_SIZE_MM, MESH_PLACE_MM)
    density_check(rep, kind, parts, got["triangles"], gold["step"]["needed_triangles"])
    want = gold.get("stl", {}).get("through_holes")
    if want is None:
        rep.line("INFO", kind, "holes", "%g holes right through" % got["through_holes"])
    elif got["open_edges"] or got["edges_used_over_twice"]:
        rep.line("INFO", kind, "holes", "not counted, the mesh is not closed")
    else:
        rep.check(got["through_holes"] == want, kind, "holes", "%g holes right through, gold %g" % (got["through_holes"], want))
    for name, tool in (("slicer", slicer_check), ("openscad", openscad_check)):
        ok, text = tool(os.path.abspath(path))
        rep.check(ok, kind, name, text)


def main():
    ap = argparse.ArgumentParser(description="Compare a produced CAD part with a gold part.")
    ap.add_argument("--gold", help="part name in gold/lit-rocket/metrics.json")
    ap.add_argument("--against", metavar="STEP", help="the solid itself, for a part that is not a gold one")
    ap.add_argument("--step")
    ap.add_argument("--stl")
    ap.add_argument("--threemf")
    a = ap.parse_args()
    if not (a.step or a.stl or a.threemf):
        ap.error("give at least one of --step, --stl, --threemf")
    if bool(a.gold) == bool(a.against):
        ap.error("give one of --gold and --against")
    metrics = json.load(open(METRICS))
    parts = {**metrics["parts"], **metrics["variants"]}
    if a.gold and a.gold not in parts:
        ap.error("unknown gold part %r; known: %s" % (a.gold, ", ".join(parts)))
    if a.step or a.against:
        try:
            import OCP  # noqa: F401
        except ImportError:
            print("judge: this Python has no OCP (OpenCascade); run judge.sh", file=sys.stderr)
            return 2
    if a.against:
        a.gold = os.path.splitext(os.path.basename(a.against))[0]
        try:
            parts = {a.gold: {"step": measure_step(a.against)}}
        except ValueError as e:
            print("judge: %s: %s" % (a.against, e), file=sys.stderr)
            return 2
    rep, gold = Report(), parts[a.gold]
    if a.step:
        judge_step(rep, a.step, gold)
    if a.stl:
        judge_mesh(rep, "stl", a.stl, gold)
    if a.threemf:
        judge_mesh(rep, "3mf", a.threemf, gold)
    print("%s: %s" % (a.gold, "FAILED, %d check(s)" % rep.failed if rep.failed else "PASSED"))
    return 1 if rep.failed else 0


if __name__ == "__main__":
    sys.exit(main())
