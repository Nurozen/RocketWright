#!/usr/bin/env python3
"""Writes the eval suite: cases/<id>.json and expected.json. `--check` compares instead of writing.

Each case is an authoring job for the product's agent: a prompt, the calls that solve it (`replay`), and, in
expected.json, what the solid must be. The numbers here are closed-form geometry worked out in this file, never
measured from a build. They have the form of agent-tasks/expected.json (make_expected.py there explains it), so
judge_eval.py can hand them to the same judge.

The cases are written for this suite and share no shape with the held-out tasks; check_heldout.py also reads
this folder."""
import json
import os
import sys
from math import asin, hypot, pi, sqrt

HERE = os.path.dirname(os.path.abspath(__file__))


# ---- geometry -------------------------------------------------------------------------------------

def rod(d, h):
    return pi * d * d / 4 * h


def r4(x):
    return round(x + 0.0, 4)


def off(bits, middle):
    """Distance from the centre of mass of signed volumes [(volume, centre)] to the middle of the box."""
    v = sum(b[0] for b in bits)
    return hypot(*(sum(b[0] * b[1][i] for b in bits) / v - middle[i] for i in range(3)))


def solid(bits, size, middle, round_faces):
    """`bits` add up to the solid; each is a signed volume with its centre."""
    return {"volume_mm3": r4(sum(b[0] for b in bits)), "size_mm_sorted": sorted(r4(s) for s in size),
            "round_faces": [[r4(d), r4(o)] for d, o in round_faces], "com_offset_mm": r4(off(bits, middle))}


# ---- the calls ------------------------------------------------------------------------------------


class Sketch:
    """A sketch as part_edit takes it, with ids that are words."""
    def __init__(self, on):
        self.f = {"kind": "sketch", "on": on, "entities": [], "constraints": [], "dimensions": []}

    def points(self, **at):
        self.f["entities"] += [{"id": k, "type": "point", "at": list(v)} for k, v in at.items()]
        return self

    def lines(self, *pairs, construction=False):
        for name, a, b in pairs:
            self.f["entities"].append({"id": name, "type": "line", "start": a, "end": b, **({"construction": True} if construction else {})})
        return self

    def arc(self, name, center, start, end):
        self.f["entities"].append({"id": name, "type": "arc", "center": center, "start": start, "end": end})
        return self

    def circle(self, name, center, d):
        self.f["entities"].append({"id": name, "type": "circle", "center": center, "radius": d / 2})
        return self

    def hold(self, kind, *of):
        self.f["constraints"].append({"type": kind, "of": list(of)})
        return self

    def size(self, name, kind, of, value, along=None):
        self.f["dimensions"].append({"name": name, "type": kind, "of": of, "value": value, **({"along": along} if along else {})})
        return self

    def box(self, w, h, width, height, centred=True):
        """A rectangle about the origin, or with a corner on it."""
        x, y = (-w / 2, -h / 2) if centred else (0, 0)
        self.points(a=(x, y), b=(x + w, y), c=(x + w, y + h), d=(x, y + h))
        self.lines(("bottom", "a", "b"), ("right", "b", "c"), ("top", "c", "d"), ("left", "d", "a"))
        self.hold("horizontal", "bottom").hold("vertical", "right").hold("horizontal", "top").hold("vertical", "left")
        if centred:
            self.lines(("diagonal", "a", "c"), construction=True).hold("midpoint", "origin", "diagonal")
        else:
            self.hold("coincident", "a", "origin")
        return self.size("Width", "length", ["bottom"], width).size("Height", "length", ["right"], height)


XY, YZ, XZ = {"plane": "xy"}, {"plane": "yz"}, {"plane": "xz"}


def create(name, description, **params):
    return [{"op": "create_part", "name": name, "description": description}] + [
        # "4" says nothing of what it measures; a length has its unit.
        {"op": "set_param", "name": k, "value": v, **({} if isinstance(v, str) else {"kind": "count"})} for k, v in params.items()]


def add(name, feature):
    return {"op": "add_feature", "name": name, "feature": feature.f if isinstance(feature, Sketch) else feature}


def extrude(sketch, distance=None, **more):
    return {"kind": "extrude", "profiles": {"sketch": sketch}, **({"distance": distance} if distance else {}), **more}


def through(sketch):
    return extrude(sketch, operation="remove", extent="through_all", both_sides=True)


# ---- the cases ------------------------------------------------------------------------------------

CASES, EXPECTED = [], {}


def case(id, part, title, prompt, first, after, follow_up, ops, *, kind="new", params=None, seed=None, before=(), cones=0, picks=False):
    want = {**first, "bodies": 1, "conical_surfaces": cones, "toroidal_surfaces": 0, "edit": {"set": follow_up, **after}}
    EXPECTED[id] = want
    lo_hi = {"bodies": 1, "volume_mm3": want["volume_mm3"], "volume_within_pct": 0.01}
    edit = {"part": part, "ops": ops, "expect": lo_hi, "label": title}
    CASES.append({
        "id": id, "title": title, "kind": kind, "part": part, "params": params or list(follow_up), "follow_up": follow_up,
        "prompt": prompt,
        # The replay picks an edge or a face by a point on it, which only a real kernel can find.
        "picks": picks,
        **({"seed": [{"part": part, "ops": seed}]} if seed else {}),
        "replay": [{"tool": "part_list", "args": {}} if kind == "new" else {"tool": "part_get", "args": {"part": part}},
                   *before,
                   {"tool": "part_edit", "args": edit},
                   {"tool": "part_get", "args": {"part": part, "outline": True}},
                   {"tool": "design_check", "args": {}},
                   {"tool": "export_file", "args": {"format": "step", "part": part, "path": "out/%s.step" % part}}],
        "said": "%s: done" % part})


LEAD = "Add a custom part to this project; it stays out of the rocket for now. "

# 1. A channel: one outline pushed along x.
def channel(n):
    return solid([(24 * 3 * n, (n / 2, 0, 1.5)), (2 * 3 * 15 * n, (n / 2, 0, 10.5))], [n, 24, 18], (n / 2, 0, 9), [])


profile = Sketch(YZ).points(a=(-12, 0), b=(12, 0), c=(12, 18), d=(9, 18), e=(9, 3), f=(-9, 3), g=(-9, 18), h=(-12, 18))
profile.lines(("under", "a", "b"), ("outer_right", "b", "c"), ("rim_right", "c", "d"), ("inner_right", "d", "e"), ("floor", "e", "f"),
              ("inner_left", "f", "g"), ("rim_left", "g", "h"), ("outer_left", "h", "a"))
for line in ("under", "rim_right", "floor", "rim_left"):
    profile.hold("horizontal", line)
for line in ("outer_right", "inner_right", "inner_left", "outer_left"):
    profile.hold("vertical", line)
profile.hold("midpoint", "origin", "under").hold("equal", "outer_right", "outer_left").hold("equal", "rim_right", "rim_left")
profile.size("Across", "length", ["under"], "24 mm").size("Leg height", "length", ["outer_right"], "18 mm")
profile.size("Leg thickness", "length", ["rim_right"], "3 mm").size("Floor thickness", "distance", ["e", "x_axis"], "3 mm", "shortest")
case("channel", "channel", "A cable channel",
     LEAD + "A cable channel, open at the top: 24 mm across and 18 mm high on the outside, 80 mm long, 3 mm thick in the floor and both legs. "
     "I may cut it longer, so give the length the name `channel_length`.",
     channel(80), channel(115), {"channel_length": "115 mm"},
     create("Cable channel", "Keeps a cable against the wall.", channel_length="80 mm")
     + [add("Profile", profile), add("Channel", extrude("Profile", "= params.channel_length"))])


# 2. A link with round ends and a slot.
def link(t):
    def stadium(r, s, sign=1):
        return sign * (pi * r * r + 2 * r * s) * 6, (0, 0, 3)
    return solid([stadium(12, 45), stadium(4, t, -1)], [69, 24, 6], (0, 0, 3), [(24, 22.5)] * 2 + [(8, t / 2)] * 2)


def stadium(s, tag, r, half):
    n = lambda k: k + tag
    s.points(**{n("m"): (-half, 0), n("n"): (half, 0), n("p"): (-half, r), n("q"): (-half, -r), n("s"): (half, -r), n("t"): (half, r)})
    s.lines((n("lower"), n("q"), n("s")), (n("upper"), n("t"), n("p")))
    s.arc(n("left"), n("m"), n("p"), n("q")).arc(n("right"), n("n"), n("s"), n("t"))
    s.hold("coincident", n("m"), "x_axis").hold("symmetric", n("m"), n("n"), "y_axis").hold("equal", n("left"), n("right"))
    for end in ("left", "right"):
        for side in ("lower", "upper"):
            s.hold("tangent", n(side), n(end))
    return s


plate = stadium(stadium(Sketch(XY), "_out", 12, 22.5), "_in", 4, 10)
plate.size("Between the round ends", "distance", ["m_out", "n_out"], "45 mm", "x").size("End radius", "radius", ["left_out"], "12 mm")
plate.size("Travel", "distance", ["m_in", "n_in"], "= params.slot_travel", "x").size("Slot half width", "radius", ["left_in"], "4 mm")
case("link", "link", "A slotted link",
     LEAD + "A flat link, 6 mm thick, with fully round ends of 12 mm radius whose centres are 45 mm apart. In the middle, along its length, a slot for an "
     "8 mm pin with round ends. The pin's centre can travel 20 mm; call that `slot_travel`.",
     link(20), link(26), {"slot_travel": "26 mm"},
     create("Slotted link", "A pin slides in its slot.", slot_travel="20 mm") + [add("Outline", plate), add("Link", extrude("Outline", "6 mm"))])


# 3. A knob: a half ball on a stem, turned from one outline.
def knob(n):
    ball = 2 / 3 * pi * 14 ** 3
    return solid([(rod(10, n), (0, 0, n / 2)), (ball, (0, 0, n + 3 / 8 * 14))], [28, 28, n + 14], (0, 0, (n + 14) / 2), [(10, 0)])


half = Sketch(XZ).points(o=(0, 0), a=(5, 0), b=(5, 15), c=(14, 15), m=(0, 15), t=(0, 29))
half.lines(("end", "o", "a"), ("stem", "a", "b"), ("collar", "b", "c"), ("middle", "t", "o")).arc("ball", "m", "c", "t")
half.hold("coincident", "o", "origin").hold("horizontal", "end").hold("vertical", "stem").hold("horizontal", "collar").hold("vertical", "middle")
half.hold("coincident", "m", "y_axis").hold("horizontal", "m", "c")
half.size("Stem radius", "length", ["end"], "5 mm").size("Stem length", "length", ["stem"], "= params.stem_length").size("Ball radius", "radius", ["ball"], "14 mm")
case("knob", "knob", "A round-topped knob",
     LEAD + "A knob: a solid half ball of 14 mm radius, flat side down, on a 10 mm stem that runs from the middle of the flat side. The stem is 15 mm long; "
     "keep that adjustable as `stem_length`.",
     knob(15), knob(21), {"stem_length": "21 mm"},
     create("Knob", "Pressed into a 10 mm hole.", stem_length="15 mm")
     + [add("Half profile", half), add("Knob", {"kind": "revolve", "profiles": {"sketch": "Half profile"}, "axis": {"axis": "z"}})])


# 4. A wedge with a hole across it.
def wedge(b):
    return solid([(600 * b, (40 / 3, 10, b / 2)), (-rod(6, b), (12, 10, b / 2))], [40, 30, b], (20, 15, b / 2), [(6, hypot(8, 5))])


tri = Sketch(XY).points(a=(0, 0), b=(40, 0), c=(0, 30), p=(12, 10)).lines(("run", "a", "b"), ("slope", "b", "c"), ("rise", "c", "a")).circle("bore", "p", 6)
tri.hold("coincident", "a", "origin").hold("horizontal", "run").hold("vertical", "rise").size("Run", "length", ["run"], "40 mm").size("Rise", "length", ["rise"], "30 mm")
tri.size("Bore", "diameter", ["bore"], "6 mm").size("Bore from the upright side", "distance", ["p", "y_axis"], "12 mm", "shortest")
tri.size("Bore from the base", "distance", ["p", "x_axis"], "10 mm", "shortest")
case("wedge", "wedge", "A wedge with a cross hole",
     LEAD + "A wedge. Seen from the side it is a right triangle with a 40 mm base and a 30 mm upright. It is 25 mm broad, and I want that as a parameter "
     "`breadth`. A 6 mm hole goes straight across the breadth, 12 mm from the upright side and 10 mm above the base.",
     wedge(25), wedge(32), {"breadth": "32 mm"},
     create("Wedge", "Sits under the launch rail.", breadth="25 mm") + [add("Side view", tri), add("Wedge", extrude("Side view", "= params.breadth"))])


# 5. A block with one counterbored hole.
def block(k):
    return solid([(36 * 24 * 16, (0, 0, 8)), (-rod(5.5, 16 - k), (0, 0, (16 - k) / 2)), (-rod(10, k), (0, 0, 16 - k / 2))],
                 [36, 24, 16], (0, 0, 8), [(5.5, 0), (10, 0)])


def block_ops(mouth):
    return (create("Mounting block", "Held by one cap screw.", **({"recess": "6 mm"} if mouth else {}))
            + [add("Footprint", Sketch(XY).box(36, 24, "36 mm", "24 mm")), add("Block", extrude("Footprint", "16 mm")),
               add("Top", {"kind": "plane", "base": XY, "offset": "16 mm"}),
               add("Screw position", Sketch({"plane": "Top"}).points(p=(0, 0)).hold("coincident", "p", "origin")),
               add("Screw hole", {"kind": "hole", "points": [{"sketch_point": "Screw position/p"}], "diameter": "5.5 mm", **mouth})])


COUNTERBORE = {"mouth": "counterbore", "recess_diameter": "10 mm", "recess_depth": "= params.recess"}
case("mounting-block", "mounting_block", "A block for a cap screw",
     LEAD + "A mounting block 36 by 24 mm and 16 mm high. In the middle of its top a 5.5 mm hole goes right down through it, with a flat-bottomed 10 mm recess "
     "6 mm deep for the head of a cap screw. Name the recess depth `recess`.",
     block(6), block(9), {"recess": "9 mm"}, block_ops(COUNTERBORE),
     # A first try without the recess: the expected volume has to catch it, and nothing of it may stay behind.
     before=[{"tool": "part_edit", "outcome": "not_applied", "args": {
         "part": "mounting_block", "ops": block_ops({}), "expect": {"volume_mm3": block(6)["volume_mm3"], "volume_within_pct": 0.01}}}])


# 6. A board with two rows of pegs.
def board(h):
    pegs = [(rod(6, h), (x, y, 4 + h / 2)) for x in (-20, 0, 20) for y in (-12, 12)]
    return solid([(70 * 50 * 4, (0, 0, 2)), *pegs], [70, 50, 4 + h], (0, 0, (4 + h) / 2), [(6, hypot(x, y)) for _, (x, y, _) in pegs])


peg = Sketch({"plane": "Board top"}).points(p=(-20, -12)).circle("peg", "p", 6).size("Peg diameter", "diameter", ["peg"], "6 mm")
peg.size("Peg from the middle, along", "distance", ["p", "y_axis"], "20 mm", "shortest").size("Peg from the middle, across", "distance", ["p", "x_axis"], "12 mm", "shortest")
case("pegboard", "pegboard", "A board with pegs",
     LEAD + "A winding board: a plate 70 by 50 mm, 4 mm thick, with six 6 mm pegs standing on it, three along the 70 mm side at 20 mm and two across at 24 mm, "
     "the group centred on the plate. The pegs are 8 mm tall; make that `peg_height`.",
     board(8), board(13), {"peg_height": "13 mm"},
     create("Winding board", "Winds the igniter leads.", peg_height="8 mm")
     + [add("Board outline", Sketch(XY).box(70, 50, "70 mm", "50 mm")), add("Board", extrude("Board outline", "4 mm")),
        add("Board top", {"kind": "plane", "base": XY, "offset": "4 mm"}), add("First peg position", peg),
        add("First peg", extrude("First peg position", "= params.peg_height", operation="add")),
        add("Pegs", {"kind": "linear_pattern", "features": [{"feature": "First peg"}], "direction": {"axis": "x"}, "count": 3, "spacing": "20 mm",
                     "second": True, "second_direction": {"axis": "y"}, "second_count": 2, "second_spacing": "24 mm"})])


# 7. A clevis: a slot between two ears and a pin hole through both.
def clevis(w, d=8, up=21):
    return solid([(30 * 20 * 30, (0, 0, 15)), (-w * 20 * 18, (0, 0, 21)), (-rod(d, 30 - w), (0, 0, up))], [30, 20, 30], (0, 0, 15), [(d, up - 15)])


gap = Sketch(XZ).points(a=(-5, 12), b=(5, 12), c=(5, 30), d=(-5, 30)).lines(("floor", "a", "b"), ("right", "b", "c"), ("top", "c", "d"), ("left", "d", "a"))
gap.hold("horizontal", "floor").hold("vertical", "right").hold("horizontal", "top").hold("vertical", "left").hold("symmetric", "a", "b", "y_axis")
gap.size("Slot width", "length", ["floor"], "= params.slot_width").size("Slot floor", "distance", ["a", "x_axis"], "12 mm", "shortest").size("Slot depth", "length", ["right"], "18 mm")
pin = Sketch(YZ).points(p=(0, 21)).circle("pin", "p", 8).hold("coincident", "p", "y_axis").size("Pin diameter", "diameter", ["pin"], "8 mm")
pin.size("Pin height", "distance", ["p", "x_axis"], "21 mm", "shortest")
CLEVIS = (create("Clevis", "Takes the end of the recovery line.", slot_width="10 mm")
          + [add("Footprint", Sketch(XY).box(30, 20, "30 mm", "20 mm")), add("Block", extrude("Footprint", "30 mm")), add("Slot outline", gap),
             add("Slot", through("Slot outline")), add("Pin position", pin), add("Pin hole", through("Pin position"))])
case("clevis", "clevis", "A clevis",
     LEAD + "A clevis cut from a block 30 mm wide, 20 mm deep and 30 mm tall. A slot 10 mm wide and 18 mm deep comes down from the top, through the whole 20 mm depth, "
     "and leaves two equal ears. An 8 mm pin hole goes through both ears across the slot, 9 mm below the top, in the middle of the depth. Slot width: `slot_width`.",
     clevis(10), clevis(12), {"slot_width": "12 mm"}, CLEVIS)


# 8. A grip: a bar with its two upper long edges rounded.
def grip(h, r=4):
    corner = (1 - pi / 4) * r * r * 90
    inset = r * (10 - 3 * pi) / (3 * (4 - pi))  # of the centroid of what a fillet takes, from the edge that was there
    return solid([(90 * 14 * h, (0, 0, h / 2)), *((-corner, (0, s * (7 - inset), h - inset)) for s in (-1, 1))],
                 [90, 14, h], (0, 0, h / 2), [(2 * r, hypot(7 - r, h / 2 - r))] * 2)


def grip_ops(h):
    return (create("Grip", "For carrying the launch box.", edge_radius="4 mm")
            + [add("Footprint", Sketch(XY).box(90, 14, "90 mm", "14 mm")), add("Bar", extrude("Footprint", "%g mm" % h)),
               add("Soft edges", {"kind": "fillet", "edges": [{"edge": [0, -7, h]}, {"edge": [0, 7, h]}], "radius": "= params.edge_radius"})])


case("grip", "grip", "A grip with two soft edges",
     LEAD + "A grip for the launch box: a straight bar 90 mm long, 14 mm wide and 10 mm high. Round only the two long edges on top, at 4 mm, and leave every other "
     "edge sharp. Give the radius the name `edge_radius`.",
     grip(10), grip(10, 2.5), {"edge_radius": "2.5 mm"}, grip_ops(10), picks=True)


# 9. A pedestal: a square block with its upper edges bevelled.
def pedestal(b):
    top = 40 - 2 * b
    cap = b / 3 * (1600 + top * top + 40 * top)
    up = b * (1600 + 2 * 40 * top + 3 * top * top) / (4 * (1600 + 40 * top + top * top))
    return solid([(1600 * (20 - b), (0, 0, (20 - b) / 2)), (cap, (0, 0, 20 - b + up))], [40, 40, 20], (0, 0, 10), [])


case("pedestal", "pedestal", "A bevelled pedestal",
     LEAD + "A pedestal for the display stand: a solid block 40 mm square and 20 mm high, with a 45 degree bevel along all four edges of the top. The bevel takes "
     "5 mm off each way; call that size `bevel`.",
     pedestal(5), pedestal(7), {"bevel": "7 mm"},
     create("Pedestal", "The foot of the display stand.", bevel="5 mm")
     + [add("Footprint", Sketch(XY).box(40, 40, "40 mm", "40 mm")), add("Block", extrude("Footprint", "20 mm")),
        add("Bevel", {"kind": "chamfer", "edges": [{"face": [0, 0, 20]}], "distance": "= params.bevel"})], picks=True)


# 10. Two rods that cross: what they share is counted once, 16/3 r^3 (Steinmetz).
def cross(n):
    return solid([(rod(12, n), (0, 0, 0)), (rod(12, n) - 16 / 3 * 6 ** 3, (0, 0, 0))], [n, n, 12], (0, 0, 0), [(12, 0)] * 2)


def rod_end(plane):
    return Sketch(plane).points(p=(0, 0)).circle("rim", "p", 12).hold("coincident", "p", "origin").size("Rod diameter", "diameter", ["rim"], "12 mm")


case("cross", "cross_bar", "Two crossed rods",
     LEAD + "A cross made of two round 12 mm rods, each 60 mm long, that pass through each other at right angles in the middle of both. It must be one solid. "
     "Both lengths follow one parameter, `rod_length`.",
     cross(60), cross(74), {"rod_length": "74 mm"},
     [add("Cross", {"kind": "boolean", "target": {"body": "f6"}, "tools": [{"body": "f12"}]})],
     # Two bodies first. The reply names them, each after the feature that made it, and the union needs those names.
     before=[{"tool": "part_edit", "args": {"part": "cross_bar", "label": "Two rods", "expect": {"bodies": 2}, "ops":
              create("Cross bar", "Spreads the parachute lines.", rod_length="60 mm")
              + [add("End of the first rod", rod_end(YZ)), add("First rod", extrude("End of the first rod", "= params.rod_length", extent="symmetric")),
                 add("End of the second rod", rod_end(XZ)), add("Second rod", extrude("End of the second rod", "= params.rod_length", extent="symmetric"))]}}])


# 11. A hub with arms: what of an arm lies in the hub is a strip of a disc.
def spider(n):
    strip = 3 * sqrt(15 ** 2 - 3 ** 2) + 15 ** 2 * asin(3 / 15)  # of the 6 mm arm, from the middle to the hub's rim
    wide = {4: [80, 80], 6: [80, 2 * (40 * sqrt(3) / 2 + 3 / 2)]}[n]
    return solid([(rod(30, 8), (0, 0, 4)), (n * (6 * 40 - strip) * 8, (0, 0, 4))], [*wide, 8], (0, 0, 4), [(30, 0)])


arm = Sketch(XY).points(a=(0, -3), b=(40, -3), c=(40, 3), d=(0, 3)).lines(("lower", "a", "b"), ("tip", "b", "c"), ("upper", "c", "d"), ("root", "d", "a"))
arm.hold("horizontal", "lower").hold("vertical", "tip").hold("horizontal", "upper").hold("vertical", "root").hold("midpoint", "origin", "root")
arm.size("Reach", "length", ["lower"], "40 mm").size("Arm width", "length", ["tip"], "6 mm")
rim = Sketch(XY).points(p=(0, 0)).circle("rim", "p", 30).hold("coincident", "p", "origin").size("Hub diameter", "diameter", ["rim"], "30 mm")
case("spider", "spider", "A hub with arms",
     LEAD + "A spider: a solid round hub, 30 mm across, with four straight arms spaced evenly around it. Hub and arms are all 8 mm thick. Each arm is 6 mm wide, "
     "square at the tip, and its tip is 40 mm from the middle of the hub. Repeat one arm rather than drawing four, with the number as `arm_count`.",
     spider(4), spider(6), {"arm_count": 6},
     create("Spider", "Centres the tube on the stand.", arm_count=4)
     + [add("Hub outline", rim), add("Hub", extrude("Hub outline", "8 mm")), add("Arm outline", arm), add("First arm", extrude("Arm outline", "8 mm", operation="add")),
        add("Arms", {"kind": "circular_pattern", "features": [{"feature": "First arm"}], "axis": {"axis": "z"}, "count": "= params.arm_count"})])


# 12. Half a disc with an eye in it.
def half_disc(t):
    return solid([(rod(50, t) / 2, (0, 4 * 25 / (3 * pi), t / 2)), (-rod(9, t), (0, 10, t / 2))], [50, 25, t], (0, 12.5, t / 2), [(50, 12.5), (9, 2.5)])


dee = Sketch(XY).points(m=(0, 0), a=(25, 0), b=(-25, 0), p=(0, 10)).lines(("flat", "b", "a")).arc("bow", "m", "a", "b").circle("eye", "p", 9)
dee.hold("coincident", "m", "origin").hold("horizontal", "flat").hold("midpoint", "m", "flat").hold("coincident", "p", "y_axis")
dee.size("Bow radius", "radius", ["bow"], "25 mm").size("Eye", "diameter", ["eye"], "9 mm").size("Eye from the flat", "distance", ["p", "x_axis"], "10 mm", "shortest")
case("lug", "lug", "A half-round lug",
     LEAD + "A lifting lug in the shape of half a disc: 25 mm radius, cut straight across its middle, 5 mm thick. A 9 mm eye goes through it on its line of symmetry, "
     "with its centre 10 mm from the straight edge. Thickness is `gauge`.",
     half_disc(5), half_disc(8), {"gauge": "8 mm"},
     create("Lifting lug", "Glued to the stand.", gauge="5 mm") + [add("Lug outline", dee), add("Lug", extrude("Lug outline", "= params.gauge"))])

# 13 and 14 change a part that is there. `seed` makes it before the agent starts.
case("edit-grip-higher", "grip", "A higher grip",
     "The grip in this project is too low to hold. Make it 16 mm high and leave the rest of it as it is, the soft edges too.",
     grip(16), grip(16, 2.5), {"edge_radius": "2.5 mm"},
     [{"op": "change_feature", "feature": "Bar", "set": {"distance": "16 mm"}}], kind="edit", seed=grip_ops(10), picks=True)
case("edit-clevis-pin", "clevis", "A bigger pin for the clevis",
     "We are changing the pin of the clevis. Its hole has to be 10 mm instead of 8, and its centre goes down to 12 mm below the top. Nothing else changes.",
     clevis(10, 10, 18), clevis(12, 10, 18), {"slot_width": "12 mm"},
     [{"op": "edit_sketch", "feature": "Pin position", "set": {"Pin diameter": "10 mm", "Pin height": "18 mm"}}], kind="edit", seed=CLEVIS)


def files():
    yield "expected.json", {"source": "make_evals.py: closed-form geometry, nothing measured", "tasks": EXPECTED}
    for c in CASES:
        yield os.path.join("cases", c["id"] + ".json"), c


def main():
    check, stale = "--check" in sys.argv[1:], []
    os.makedirs(os.path.join(HERE, "cases"), exist_ok=True)
    wanted = {}
    for name, value in files():
        wanted[name] = json.dumps(value, indent=1) + "\n"
    have = {"expected.json", *(os.path.join("cases", n) for n in os.listdir(os.path.join(HERE, "cases")))}
    for name in sorted(have | set(wanted)):
        path = os.path.join(HERE, name)
        old = open(path, encoding="utf-8").read() if os.path.exists(path) else None
        if old == wanted.get(name):
            continue
        stale.append(name)
        if check:
            continue
        if name in wanted:
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(wanted[name])
        else:
            os.remove(path)
    if check and stale:
        print("evals: not as make_evals.py writes them: %s" % ", ".join(stale))
        return 1
    print("evals: %d cases %s" % (len(CASES), "as written" if check else "written"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
