"""OpenCascade builds of the twelve T tasks, for the judge's self-test: each task's shape, its shape
after the named edit, and four deliberately wrong ones; and light assemblies with moved wire holes for
E04. Dimensions come from the prompts in tasks.md, not from expected.json, so a pass also checks those
closed-form numbers."""
import math
import os
import sys

from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon, BRepBuilderAPI_MakeWire, BRepBuilderAPI_MakeEdge
from OCP.BRepPrimAPI import BRepPrimAPI_MakePrism, BRepPrimAPI_MakeRevol
from OCP.BRep import BRep_Builder
from OCP.TopAbs import TopAbs_SOLID
from OCP.TopoDS import TopoDS_Compound
from OCP.gp import gp_Ax1, gp_Ax2, gp_Circ, gp_Dir, gp_Pnt, gp_Vec

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "lit-rocket"))
from rebuild_from_brief import X, Y, Z, box, carrier, cut, cyl, explore, fuse, light_assembly, move, rounded_plate, turn  # noqa: E402


def polygon(points):
    poly = BRepBuilderAPI_MakePolygon()
    for p in points:
        poly.Add(gp_Pnt(*p))
    poly.Close()
    return BRepBuilderAPI_MakeFace(poly.Wire()).Face()


def revolve(face, degrees=360):
    return BRepPrimAPI_MakeRevol(face, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(*Z)), math.radians(degrees)).Shape()


def lathe(*profile):
    """A closed profile of (radius, height) points turned about Z."""
    return revolve(polygon([(r, 0, z) for r, z in profile]))


def drill(d, spots):
    return [cyl(d, 200, (x, y, -100), Z) for x, y in spots]


def circle(n, d):
    return [(d / 2 * math.cos(2 * math.pi * k / n), d / 2 * math.sin(2 * math.pi * k / n)) for k in range(n)]


def ring(thickness=5, holes=0, on=50):
    return cut(cyl(63, thickness, (0, 0, 0), Z), *drill(38, [(0, 0)]), *drill(6, circle(holes, on)))


def bracket(height=30):
    body = fuse(box(0, 40, 0, 20, 0, 3), box(37, 40, 0, 20, 0, height))
    return cut(body, cyl(4.2, 3, (10, 10, 0), Z), cyl(4.2, 3, (25, 10, 0), Z), cyl(4.2, 3, (37, 10, 18), X))


def open_box(wall=2):
    return cut(box(0, 60, 0, 40, 0, 25), box(wall, 60 - wall, wall, 40 - wall, wall, 25))


def nose_weight(chamfer=2):
    c = chamfer
    return lathe((4, 0), (15 - c, 0), (15, c), (15, 40 - c), (15 - c, 40), (4, 40))


def standoff(height=12):
    corners = [(8 / math.sqrt(3) * math.cos(math.radians(60 * k)), 8 / math.sqrt(3) * math.sin(math.radians(60 * k)), 0)
               for k in range(6)]
    return cut(BRepPrimAPI_MakePrism(polygon(corners), gp_Vec(0, 0, height)).Shape(), *drill(3.2, [(0, 0)]))


def bulkhead(boss=20):
    return lathe((3.3, 0), (31.5, 0), (31.5, 4), (boss / 2, 4), (boss / 2, 14), (3.3, 14))


def rail(count=5, pitch=20):
    return cut(box(-50, 50, -10, 10, 0, 4), *drill(5, [((k - (count - 1) / 2) * pitch, 0) for k in range(count)]))


def bolt_circle(count=6, on=44):
    return cut(cyl(60, 3, (0, 0, 0), Z), *drill(10, [(0, 0)]), *drill(5, circle(count, on)))


def transition(length=40):
    return lathe((31, 0), (33, 0), (19, length), (17, length))


def swept_rod(radius=30):
    round_end = gp_Circ(gp_Ax2(gp_Pnt(radius, 0, 0), gp_Dir(*Y)), 2)
    return revolve(BRepBuilderAPI_MakeFace(BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(round_end).Edge()).Wire()).Face(), 90)


def shapes():
    """{task id: (shape, edited shape)}"""
    return {
        "T01": (ring(), ring(thickness=8)),
        "T02": (ring(holes=3), ring(holes=5)),
        "T03": (bracket(), bracket(height=45)),
        "T04": (open_box(), open_box(wall=3)),
        "T05": (nose_weight(), nose_weight(chamfer=3)),
        "T06": (standoff(), standoff(height=20)),
        "T07": (bulkhead(), bulkhead(boss=26)),
        "T08": (rail(), rail(count=4, pitch=25)),
        "T09": (bolt_circle(), bolt_circle(count=8)),
        "T10": (rounded_plate(0, 50, 0, 30, 0, 5, 5), rounded_plate(0, 50, 0, 30, 0, 5, 8)),
        "T11": (transition(), transition(length=55)),
        "T12": (swept_rod(), swept_rod(radius=45)),
    }


def wrong_shapes():
    """Right volume and size, holes in the wrong place: [(task id, what is wrong, shape, the checks
    that must fail under each pass condition)]."""
    bunched = [(25 * math.cos(math.radians(a)), 25 * math.sin(math.radians(a))) for a in (0, 30, 60)]
    return [
        # Holes on 44 just touch the 38 mm bore, so that file is not a valid solid either.
        ("T02", "vent holes on a 44 mm circle", ring(holes=3, on=44), {2: {"valid solid"}, 3: {"round axes"}}),
        ("T08", "pitch 18", rail(pitch=18), {3: {"round axes"}}),
        ("T09", "bolt circle 40 mm", bolt_circle(on=40), {3: {"round axes"}}),
        ("T02", "vent holes bunched 30 degrees apart", cut(ring(), *drill(6, bunched)), {3: {"balance"}}),
    ]


def lit(hole_at=15, hole_turn=0, strip_shift=0):
    """The brief's light assembly with its wire holes moved, and one strip shifted along the tube."""
    tube, _, strip, *strips = explore(light_assembly(), TopAbs_SOLID)
    result, builder = TopoDS_Compound(), BRep_Builder()
    builder.MakeCompound(result)
    for body in (tube, move(carrier(hole_at, hole_turn), z=10), move(strip, z=strip_shift), *strips):
        builder.Add(result, body)
    return result


def wire_hole_fixes():
    """For E04, along Z where gold runs along X: [(what was done, shape, the one check that must fail)]"""
    round_wall = lit(hole_turn=45)
    return [
        ("holes 3.5 mm from the carrier's end", lit(hole_at=3.5), None),
        ("holes turned 45 degrees", round_wall, None),
        ("the same clocked 37, along Y, off the origin", move(turn(turn(round_wall, Z, 37), X, 90), 11, -7, 5), None),
        ("holes moved only 3 mm", lit(hole_at=18), "way out"),
        ("holes at 3.5 mm and a strip shifted 2 mm", lit(hole_at=3.5, strip_shift=2), "unchanged"),
    ]


def elsewhere(shape):
    """The same part built along other axes and away from the origin."""
    return move(turn(turn(shape, Y, 90), X, 90), 11, -7, 5)
