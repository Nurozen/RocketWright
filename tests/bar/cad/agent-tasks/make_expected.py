"""Closed-form expected values for the agent task set (bar B4).
Run: python3 make_expected.py > expected.json

Volumes are exact geometry in mm^3. `size_mm_sorted` is the bounding-box size, ascending, so the
part may be built in any axis-aligned orientation. `round_faces` lists the round faces the part must
have, frame-free: each is [diameter, offset], where offset is the distance from the face's axis to
the centre of the part's bounding box, measured square to the axis. A round face is a cylindrical
surface; faces on one axis with one diameter count once. `com_offset_mm` is the distance from the centre of mass to the centre of the
bounding box, which catches holes that are the right size and distance out but unevenly spaced.
`edit.set` names the parameters the judge
sets (the prompts tell the agent to create them under these names)."""
import json
from math import pi, sqrt, hypot

def cyl(d, h): return pi * d * d / 4 * h
def frustum(r1, r2, h): return pi * h / 3 * (r1 * r1 + r1 * r2 + r2 * r2)
def chamfer_ring(r, c): return 2 * pi * (r - c / 3) * (c * c / 2)   # Pappus: a c x c triangle at outer radius r
def r4(x): return round(x, 4)

T = {}
def task(id, volume, size, round_faces, bodies=1, edit=None, cones=0, tori=0, note="", com=0.0):
    T[id] = {"volume_mm3": r4(volume), "size_mm_sorted": sorted(r4(s) for s in size), "bodies": bodies,
             "round_faces": [[r4(d), r4(o)] for d, o in round_faces], "com_offset_mm": r4(com), "conical_surfaces": cones,
             "toroidal_surfaces": tori, "edit": edit, "note": note}
def edit(setp, volume, size, round_faces, com=0.0):
    return {"set": setp, "volume_mm3": r4(volume), "size_mm_sorted": sorted(r4(s) for s in size),
            "round_faces": [[r4(d), r4(o)] for d, o in round_faces], "com_offset_mm": r4(com)}

ring = [(63, 0), (38, 0)]
task("T01-spacer-ring", cyl(63, 5) - cyl(38, 5), [63, 63, 5], ring,
     edit=edit({"thickness": "8 mm"}, cyl(63, 8) - cyl(38, 8), [63, 63, 8], ring))
v = cyl(63, 5) - cyl(38, 5)
task("T02-vented-ring", v - 3 * cyl(6, 5), [63, 63, 5], ring + [(6, 25)] * 3,
     edit=edit({"hole_count": 5}, v - 5 * cyl(6, 5), [63, 63, 5], ring + [(6, 25)] * 5))
# L bracket. Base 40 x 20 x 3; the upright is the last 3 mm of the 40, rising to `height` overall.
# Base holes 10 and 25 from the free end on the centre line; upright hole centred, 18 above the bottom.
def lbr(h): return 40 * 20 * 3 + (h - 3) * 20 * 3 - 3 * cyl(4.2, 3)
def lbr_holes(h): return [(4.2, 10), (4.2, 5), (4.2, abs(18 - h / 2))]
def lbr_com(h):
    hole = cyl(4.2, 3)
    bits = [(2400, (20, 1.5)), ((h - 3) * 60, (38.5, (h + 3) / 2)), (-hole, (10, 1.5)), (-hole, (25, 1.5)), (-hole, (38.5, 18))]
    v = sum(b[0] for b in bits)
    return hypot(sum(b[0] * b[1][0] for b in bits) / v - 20, sum(b[0] * b[1][1] for b in bits) / v - h / 2)
task("T03-l-bracket", lbr(30), [40, 20, 30], lbr_holes(30), com=lbr_com(30),
     edit=edit({"height": "45 mm"}, lbr(45), [40, 20, 45], lbr_holes(45), com=lbr_com(45)))
def box(w): return 60 * 40 * 25 - (60 - 2 * w) * (40 - 2 * w) * (25 - w)
def box_com(w):
    cav = (60 - 2 * w) * (40 - 2 * w) * (25 - w)
    return abs((60000 * 12.5 - cav * (w + 25) / 2) / (60000 - cav) - 12.5)
task("T04-open-box", box(2), [60, 40, 25], [], com=box_com(2), edit=edit({"wall": "3 mm"}, box(3), [60, 40, 25], [], com=box_com(3)))
def slug(c): return cyl(30, 40) - cyl(8, 40) - 2 * chamfer_ring(15, c)
task("T05-nose-weight", slug(2), [30, 30, 40], [(30, 0), (8, 0)], cones=2,
     edit=edit({"chamfer": "3 mm"}, slug(3), [30, 30, 40], [(30, 0), (8, 0)]))
hexa = sqrt(3) / 2 * 8 * 8
task("T06-hex-standoff", hexa * 12 - cyl(3.2, 12), [8, 16 / sqrt(3), 12], [(3.2, 0)],
     edit=edit({"height": "20 mm"}, hexa * 20 - cyl(3.2, 20), [8, 16 / sqrt(3), 20], [(3.2, 0)]))
def bulk(b): return cyl(63, 4) + cyl(b, 10) - cyl(6.6, 14)
def bulk_com(b): return abs((cyl(63, 4) * 2 + cyl(b, 10) * 9 - cyl(6.6, 14) * 7) / bulk(b) - 7)
task("T07-revolved-bulkhead", bulk(20), [63, 63, 14], [(63, 0), (20, 0), (6.6, 0)], com=bulk_com(20),
     edit=edit({"boss_diameter": "26 mm"}, bulk(26), [63, 63, 14], [(63, 0), (26, 0), (6.6, 0)], com=bulk_com(26)))
def rail(n, p): return [(5, abs((i - (n - 1) / 2) * p)) for i in range(n)]
task("T08-hole-rail", 100 * 20 * 4 - 5 * cyl(5, 4), [100, 20, 4], rail(5, 20),
     edit=edit({"hole_count": 4, "pitch": "25 mm"}, 100 * 20 * 4 - 4 * cyl(5, 4), [100, 20, 4], rail(4, 25)))
def bc(n): return cyl(60, 3) - cyl(10, 3) - n * cyl(5, 3)
task("T09-bolt-circle", bc(6), [60, 60, 3], [(60, 0), (10, 0)] + [(5, 22)] * 6,
     edit=edit({"hole_count": 8}, bc(8), [60, 60, 3], [(60, 0), (10, 0)] + [(5, 22)] * 8))
def rp(r): return (50 * 30 - (4 - pi) * r * r) * 5
def rp_faces(r): return [(2 * r, hypot(25 - r, 15 - r))] * 4
task("T10-rounded-plate", rp(5), [50, 30, 5], rp_faces(5),
     edit=edit({"corner_radius": "8 mm"}, rp(8), [50, 30, 5], rp_faces(8)))
def tr(L): return frustum(33, 19, L) - frustum(31, 17, L)
def fz(r1, r2, h): return h * (r1 * r1 + 2 * r1 * r2 + 3 * r2 * r2) / (4 * (r1 * r1 + r1 * r2 + r2 * r2))   # frustum centroid from the r1 end
def tr_com(L): return abs((frustum(33, 19, L) * fz(33, 19, L) - frustum(31, 17, L) * fz(31, 17, L)) / tr(L) - L / 2)
task("T11-transition-shell", tr(40), [66, 66, 40], [], cones=2, com=tr_com(40),
     edit=edit({"length": "55 mm"}, tr(55), [66, 66, 55], [], com=tr_com(55)))
def sw(R): return pi * 2 * 2 * (pi / 2 * R)
def sw_com(R): return sqrt(2) * abs((R + 4 / (4 * R)) * 2 / pi - (R + 2) / 2)   # torus sector centroid on the bisector
task("T12-swept-rod", sw(30), [4, 32, 32], [], tori=1, com=sw_com(30),
     edit=edit({"path_radius": "45 mm"}, sw(45), [4, 47, 47], [], com=sw_com(45)),
     note="a quarter arc lying in a plane, ends square to the path")

# Edits to the gold sled. Round faces are judged against the gold sled's own cylinders
# (gold/lit-rocket/metrics.json) with the stated differences, in the brief's frame.
G = 48731.11908
T["E01-sled-taller-walls"] = {
    "volume_mm3": r4(G + 2 * 70 * 2 * 4), "size_mm_sorted": [37, 58, 150], "bodies": 1,
    "gold_variant": "sled-walls-24", "gold": "sled", "differences": "the two wall-top rounds are 4 mm higher (Z + 4); every other round face as gold",
    "note": "walls 20 -> 24 tall. At 24 the rounded tops reach hypot(19, 23) + 1 = 30.83 from the bore axis, inside the 31.5 bore radius; 25 would not fit."}
T["E02-sled-third-strap-slot"] = {
    "volume_mm3": r4(G - 12 * 3 * 3), "size_mm_sorted": [33, 58, 150], "bodies": 1,
    "gold_variant": "sled-third-slot", "gold": "sled", "differences": "none in round faces",
    "probes": [{"along": "Z", "at_xy": [113, 0], "expect": "clear"}],
    "note": "one more 12 x 3 square-cornered slot through the plate, centred at X 113, Y 0"}
T["E03-sled-move-switch-hole"] = {
    "volume_mm3": r4(G), "size_mm_sorted": [33, 58, 150], "bodies": 1,
    "gold_variant": "sled-switch-10", "gold": "sled", "differences": "the 6.2 switch hole's axis is at X = 10 instead of X = 6",
    "probes": [{"along": "Z", "at_xy": [10, 0], "expect": "clear"}, {"along": "Z", "at_xy": [4.0, 0], "expect": "material"}],
    "note": "volume unchanged; the centre of mass moves %.4f mm toward the near end (X decreases), because a hole moved toward the far end" % (pi * 3.1 ** 2 * 3 * 4 / G)}
# E04 has no one right answer: the holes may move along the flats past the strip ends, or round the tube.
T["E04-carrier-clear-wire-holes"] = {
    "fixture": "night-launch-lit", "gold": "light-assembly", "bodies": 6,
    "unchanged_bodies": "the clear tube and the four strips: volume and centre of mass as in the gold assembly",
    "carrier": {"gold": "carrier", "volume_rel": 0.01},
    "holes": {"count": 4, "diameter_mm": 6, "axis": "crosses the tube axis square to it"},
    "passage": {"diameter_mm": 5.9, "from_axis_mm": [17, 26], "max_shared_mm3": 0.01},
    "note": "the gold assembly fails on the passage: each strip lies over its hole (hole X 22 to 28, strip from 17.2)"}
print(json.dumps({"about": "closed-form expected values, mm and mm^3; see make_expected.py for the conventions", "tasks": T}, indent=1))
