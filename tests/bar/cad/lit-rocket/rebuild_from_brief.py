"""Rebuild the lit-rocket parts from brief.md alone. Usage: rebuild_from_brief.py <outdir>

The LED, strip and sled run along X as in the brief; the carrier and assembly run along Z.
"""
import math
import sys
from pathlib import Path

from OCP.Bnd import Bnd_Box
from OCP.BRep import BRep_Builder
from OCP.BRepAlgoAPI import BRepAlgoAPI_Common, BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse
from OCP.BRepBndLib import BRepBndLib
from OCP.BRepBuilderAPI import BRepBuilderAPI_Transform
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepGProp import BRepGProp
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder
from OCP.GProp import GProp_GProps
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Writer
from OCP.StlAPI import StlAPI_Writer
from OCP.TopAbs import TopAbs_EDGE, TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.TopoDS import TopoDS, TopoDS_Compound
from OCP.collections import List_TopoDS_Shape
from OCP.gp import gp_Ax1, gp_Ax2, gp_Dir, gp_Pnt, gp_Trsf, gp_Vec

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)


def box(x0, x1, y0, y1, z0, z1):
    return BRepPrimAPI_MakeBox(gp_Pnt(x0, y0, z0), gp_Pnt(x1, y1, z1)).Shape()


def cyl(d, length, start, axis):
    return BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(*start), gp_Dir(*axis)), d / 2, length).Shape()


def boolean(op, a, tools):
    args, others = List_TopoDS_Shape(), List_TopoDS_Shape()
    args.Append(a)
    for t in tools:
        others.Append(t)
    algo = op()
    algo.SetArguments(args)
    algo.SetTools(others)
    algo.Build()
    if not algo.IsDone():
        raise RuntimeError(f"{op.__name__} failed")
    clean = ShapeUpgrade_UnifySameDomain(algo.Shape())
    clean.Build()
    return clean.Shape()


def fuse(a, *tools):
    return boolean(BRepAlgoAPI_Fuse, a, tools)


def cut(a, *tools):
    return boolean(BRepAlgoAPI_Cut, a, tools)


def move(shape, x=0, y=0, z=0):
    t = gp_Trsf()
    t.SetTranslation(gp_Vec(x, y, z))
    return BRepBuilderAPI_Transform(shape, t).Shape()


def turn(shape, axis, degrees):
    t = gp_Trsf()
    t.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(*axis)), math.radians(degrees))
    return BRepBuilderAPI_Transform(shape, t).Shape()


def explore(shape, kind):
    ex = TopExp_Explorer(shape, kind)
    while ex.More():
        yield ex.Current()
        ex.Next()


def bounds(shape):
    b = Bnd_Box()
    BRepBndLib.AddOptimal_s(shape, b, False, False)
    lo, hi = b.CornerMin(), b.CornerMax()
    return (lo.X(), lo.Y(), lo.Z()), (hi.X(), hi.Y(), hi.Z())


def volume(shape):
    props = GProp_GProps()
    BRepGProp.VolumePropertiesGK_s(shape, props, 1e-6)
    return props.Mass()


def rounded_plate(x0, x1, y0, y1, z0, z1, r):
    plate = box(x0, x1, y0, y1, z0, z1)
    fillet = BRepFilletAPI_MakeFillet(plate)
    done = []
    for edge in explore(plate, TopAbs_EDGE):  # each edge is met twice, once per face
        lo, hi = bounds(edge)
        if hi[2] - lo[2] > (z1 - z0) / 2 and not any(edge.IsSame(e) for e in done):
            fillet.Add(r, TopoDS.Edge(edge))
            done.append(edge)
    return fillet.Shape()


def sled(length=150):
    width, thick = 58, 3
    rail_d, bore_d, rail_y, rail_z = 11, 6.6, 20, -7.5
    wall_len, wall_t, wall_h, wall_gap, wall_end = 70, 2, 20, 36, 2
    wall_x1 = length - wall_end
    wall_x0 = wall_x1 - wall_len
    slot_x = (wall_x0 + wall_x1) / 2
    posts = [(x, y) for x in (16, 74) for y in (-11.5, 11.5)]

    solids, holes = [], [cyl(6.2, thick, (6, 0, -thick), Z)]
    for side in (-1, 1):
        solids.append(cyl(rail_d, length, (0, side * rail_y, rail_z), X))
        holes.append(cyl(bore_d, length, (0, side * rail_y, rail_z), X))
        # Wall with a full half-round top: 1 mm rounding on both edges of a 2 mm wall.
        y = side * (wall_gap + wall_t) / 2
        top = wall_h - wall_t / 2
        solids.append(box(wall_x0, wall_x1, y - wall_t / 2, y + wall_t / 2, 0, top))
        solids.append(cyl(wall_t, wall_len, (wall_x0, y, top), X))
        holes.append(box(slot_x - 6, slot_x + 6, side * 12 - 1.5, side * 12 + 1.5, -thick, 0))
    for x, y in posts:
        solids.append(cyl(6, 5, (x, y, 0), Z))
        holes.append(cyl(2.2, 5 + thick, (x, y, -thick), Z))
    plate = rounded_plate(0, length, -width / 2, width / 2, -thick, 0, 1)
    return cut(fuse(plate, *solids), *holes)


PITCH, STRIP_T = 16.6, 0.3


def led():
    size, tall, window_d, window_deep = 5, 1.6, 4, 0.6
    mid, top = PITCH / 2, STRIP_T + tall
    body = fuse(box(0, PITCH, -5, 5, 0, STRIP_T),
                box(mid - size / 2, mid + size / 2, -size / 2, size / 2, STRIP_T, top))
    return cut(body, cyl(window_d, window_deep, (mid, 0, top - window_deep), Z))


def light_strip(count=16):
    one = led()
    return fuse(one, *[move(one, x=PITCH * k) for k in range(1, count)])


CARRIER_D, FLAT_W, CARRIER_L = 38, 10.4, 280
FLAT_R = math.sqrt((CARRIER_D / 2) ** 2 - (FLAT_W / 2) ** 2)


def carrier(hole_at=15, hole_turn=0):
    """Axis along Z, wire-hole end at Z = 0. The brief's holes are the defaults; the judge's self-test moves them."""
    f, r = FLAT_R, CARRIER_D / 2
    square = box(-f, f, -f, f, 0, CARRIER_L)  # its sides are the four flats
    outside = boolean(BRepAlgoAPI_Common, cyl(CARRIER_D, CARRIER_L, (0, 0, 0), Z), [square])
    far = r + 1
    return cut(outside, cyl(35, CARRIER_L, (0, 0, 0), Z),
               *[turn(cyl(6, 2 * far, (-far, 0, hole_at), X), Z, hole_turn + a) for a in (0, 90)])


def light_assembly(tube_length=300, count=16):
    """Axis along Z: clear tube, carrier and four strips as six separate solids."""
    tube = cut(cyl(66, tube_length, (0, 0, 0), Z), cyl(63, tube_length, (0, 0, 0), Z))
    # Turning about Y by -90 takes X to Z and leaves the LEDs facing -X.
    strip = move(turn(light_strip(count), Y, -90), x=-FLAT_R, z=(tube_length - PITCH * count) / 2)
    bodies = [tube, move(carrier(), z=(tube_length - CARRIER_L) / 2)]
    bodies += [turn(strip, Z, 90 * k) for k in range(4)]
    result, builder = TopoDS_Compound(), BRep_Builder()
    builder.MakeCompound(result)
    for body in bodies:
        for solid in explore(body, TopAbs_SOLID):
            builder.Add(result, solid)
    return result


def export(shape, path):
    step = STEPControl_Writer()
    step.Transfer(shape, STEPControl_AsIs)
    step.Write(f"{path}.step")
    BRepMesh_IncrementalMesh(shape, 0.01, False, 0.1, True)
    stl = StlAPI_Writer()
    stl.ASCIIMode = False
    if not stl.Write(shape, f"{path}.stl"):
        raise RuntimeError(f"could not write {path}.stl")


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    parts = {
        "sled": sled(),
        "led": led(),
        "light-strip": light_strip(),
        "carrier": carrier(),
        "light-assembly": light_assembly(),
        "sled-L170": sled(length=170),
        "light-strip-n12": light_strip(count=12),
        "light-assembly-tube320": light_assembly(tube_length=320),
    }
    for name, shape in parts.items():
        export(shape, out / name)
        lo, hi = bounds(shape)
        size = " x ".join(f"{b - a:.3f}" for a, b in zip(lo, hi))
        solids = len(list(explore(shape, TopAbs_SOLID)))
        print(f"{name:24} {volume(shape):12.3f} mm^3  {size}  solids {solids}")


if __name__ == "__main__":
    main()
