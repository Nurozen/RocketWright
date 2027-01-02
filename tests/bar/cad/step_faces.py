#!/usr/bin/env python3
"""The flat faces of a STEP file: where each one is and which way it faces.

  judge.sh --faces part.step [--at '[[x, y, z], ...]']

Prints one JSON object. `faces` has every flat face: its middle, the direction out of the solid, its area, the
diameter when it is a whole disc (one circle for an outline), and in `holds` which of the points of `--at` lie on it.
`elsewhere` lists the points that are on no flat face. A program that says which of its faces give off light says it
by name; this tells where such a face is from the exported solid alone. Exit status: 0, or 2 when it could not run.
"""
import argparse
import json
import sys

import numpy as np

import judge_part as j

# How far a point may be from a face and still be on it, mm. A program that writes a point to 1e-6 is far inside it,
# and the shallowest step of the lit rocket's parts is 0.3 mm.
ON_FACE_MM = 0.005


def flat_faces(shape, points):
    from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Surface
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeVertex
    from OCP.BRepExtrema import BRepExtrema_DistShapeShape
    from OCP.BRepGProp import BRepGProp
    from OCP.gp import gp_Pnt
    from OCP.GProp import GProp_GProps
    from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED, TopAbs_SOLID
    from OCP.TopoDS import TopoDS
    to_edge = getattr(TopoDS, "Edge_s", None) or TopoDS.Edge
    to_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face

    out = []
    for solid in j.unique(shape, TopAbs_SOLID):
        for face in map(to_face, j.unique(solid, TopAbs_FACE)):
            surface = BRepAdaptor_Surface(face)
            if "Plane" not in str(surface.GetType()):
                continue
            plane = surface.Plane()
            normal = j._xyz(plane.Axis().Direction())
            if not plane.Position().Direct():
                normal = -normal
            if face.Orientation() == TopAbs_REVERSED:
                normal = -normal
            g = GProp_GProps()
            BRepGProp.SurfaceProperties_s(face, g)
            middle = j._xyz(g.CentreOfMass())
            # A circle may be written as several arcs.
            curves = [BRepAdaptor_Curve(to_edge(e)) for e in j.unique(face, TopAbs_EDGE)]
            disc = None
            if curves and all("Circle" in str(c.GetType()) for c in curves):
                radii = [c.Circle().Radius() for c in curves]
                centred = all(np.linalg.norm(j._xyz(c.Circle().Location()) - middle) < 1e-4 for c in curves)
                if centred and max(radii) - min(radii) < 1e-4 and abs(g.Mass() - np.pi * radii[0] ** 2) < 1e-3:
                    disc = round(2 * radii[0], 6)
            holds = []
            for i, p in enumerate(points):
                if abs(np.dot(np.array(p) - middle, normal)) > ON_FACE_MM:
                    continue
                d = BRepExtrema_DistShapeShape(BRepBuilderAPI_MakeVertex(gp_Pnt(*p)).Vertex(), face)
                if d.IsDone() and d.Value() <= ON_FACE_MM:
                    holds.append(i)
            out.append({"middle_mm": [round(float(v), 6) + 0.0 for v in middle],
                        "out": [round(float(v), 9) + 0.0 for v in normal],
                        "area_mm2": round(float(g.Mass()), 6), "disc_mm": disc, "holds": holds})
    return sorted(out, key=lambda f: (f["middle_mm"], f["out"]))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--faces", required=True, metavar="STEP")
    ap.add_argument("--at", default="[]", metavar="JSON")
    a = ap.parse_args()
    try:
        points = json.loads(a.at)
        faces = flat_faces(j.read_step(a.faces), points)
    except (ValueError, OSError) as e:
        print("%s: %s" % (a.faces, e), file=sys.stderr)
        return 2
    held = {i for f in faces for i in f["holds"]}
    print(json.dumps({"faces": faces, "elsewhere": [i for i in range(len(points)) if i not in held]}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
