#!/usr/bin/env python3
"""Judge the STEP file an agent made for one task of agent-tasks/tasks.md.

  judge.sh --task T02-vented-ring --step part.step [--edit-step edited.step]
  judge.sh --task E03-sled-move-switch-hole --step sled.step
  judge.sh --task E04 --step payload-section.step

Expected values come from agent-tasks/expected.json (conventions: make_expected.py). A T task is
compared with those numbers, free of any frame; `--edit-step` is the same part after the task's named
edit. An E task is judged against its gold variant with judge_part.py's checks, then probed. The short
id (T02) works too.

Standard output is one JSON object; the lines a person reads, as judge_part.py prints them, go to
standard error. The object has the `task`, the overall `verdict` ("pass" or "fail") and, for each pass
condition of tasks.md that a file can answer, one entry of `conditions`: its number there, what it
asks, its `verdict` and the `checks` behind it. `left_to_harness` lists the numbers of the others,
which need the project, so "pass" here is not yet a passed task. A condition passes only when a check
passed and none failed: one that could not be judged fails. The follow-up (condition 4 of a T task)
is judged apart from the submitted part, so a missing or unreadable follow-up fails that condition
alone. Exit status: 0 pass, 1 fail, 2 the judge could not run (and there is no JSON).

E04 (clear the wire holes of the light assembly) has no one right answer, so it is judged by what must
hold. The file is laid into gold's frame by the turn, of those judge_part.py knows for assemblies, that
best places the clear tube and the four strips. These must be where gold has them; the body left over
is the carrier, with gold's size and nearly its volume. A wire hole is a 6 mm cylinder on one side of
the tube's axis: a hole drilled right across counts once for each side on which its faces have
corners, which is where the wall is cut. From each hole a slightly thinner pin, run outward from the
bore, must touch no body.
"""
import argparse
import json
import os
import sys
import traceback

import numpy as np

import judge_part as j

EXPECTED = os.path.join(j.HERE, "agent-tasks", "expected.json")
# How far from square to the tube a wire hole may be, as the sine of the angle: 0.02 mm at the wall.
SQUARE_SIN = 0.001
# The pass conditions of tasks.md that the judge answers, and those that need the project instead.
T_CONDITIONS = {2: "the exported part's bodies, volume and size", 3: "its round faces, cones, tori, balance and b-splines",
                4: "the part after the follow-up change"}
E_CONDITIONS = {2: "the exported part matches the gold variant", 3: "the probes hold"}
E04_CONDITIONS = {2: "the exported payload section has clear wire holes and is otherwise as in gold"}


class TaskReport(j.Report):
    """Files each line under the pass condition being judged (`now`)."""
    def __init__(self, conditions):
        super().__init__()
        self.conditions = {n: {"condition": n, "asks": asks, "verdict": "fail", "checks": []} for n, asks in conditions.items()}
        self.now = 2

    def line(self, verdict, kind, check, text):
        self.conditions[self.now]["checks"].append({"verdict": verdict.lower(), "file": kind, "check": check, "text": text})
        print("%-7s %-4s %-12s %s" % (verdict, kind, check, text), file=sys.stderr, flush=True)

    def attempt(self, kind, judge, *args):
        """A file that OpenCascade chokes on is a failed file; it must not take the other results with it."""
        try:
            judge(self, *args)
        except Exception as e:  # OCP raises its own types, which share no useful base
            traceback.print_exc()
            self.line("FAIL", kind, "readable", "the judge stopped on this file: %s: %s" % (type(e).__name__, e))

    def result(self, task, harness):
        for n, c in self.conditions.items():
            verdicts = [x["verdict"] for x in c["checks"]]
            if "pass" not in verdicts and "fail" not in verdicts:
                self.now = n
                self.line("FAIL", "step", "not judged", "an earlier failure kept the judge from this condition")
            elif "fail" not in verdicts and "skipped" not in verdicts:
                c["verdict"] = "pass"
        done = list(self.conditions.values())
        return {"task": task, "verdict": "pass" if all(c["verdict"] == "pass" for c in done) else "fail",
                "conditions": done, "left_to_harness": harness}


def expected_checks(rep, kind, path, want, shape_condition, faces_condition):
    rep.now = shape_condition
    try:
        got = j.measure_step(path)
    except (ValueError, OSError) as e:
        rep.line("FAIL", kind, "readable", "%s: %s" % (path, e))
        return
    j.solid_check(rep, got, kind)
    rep.check(got["body_count"] == want["bodies"], kind, "bodies", "%d, expected %d" % (got["body_count"], want["bodies"]))
    rel = got["volume_mm3"] / want["volume_mm3"] - 1
    rep.check(abs(rel) <= j.STEP_VOLUME_REL, kind, "volume", "%.4f mm3, expected %.4f, off by %+.4f %% (limit %.2f %%)"
              % (got["volume_mm3"], want["volume_mm3"], rel * 100, j.STEP_VOLUME_REL * 100))
    have, size = sorted(j.size_of(got)), sorted(want["size_mm_sorted"])
    worst = max(abs(a - b) for a, b in zip(have, size))
    rep.check(worst <= j.STEP_SIZE_MM, kind, "size", "%s mm, expected %s, worst side off by %.4f mm (limit %s)"
              % (j.fmt(have), j.fmt(size), worst, j.STEP_SIZE_MM))
    rep.now = faces_condition
    round_faces_check(rep, kind, got, want["round_faces"])
    off = float(np.linalg.norm(j.offset_of(got)))
    rep.check(abs(off - want["com_offset_mm"]) <= j.STEP_PLACE_MM, kind, "balance",
              "centre of mass %.4f mm from the middle of the box, expected %.4f (limit %s)" % (off, want["com_offset_mm"], j.STEP_PLACE_MM))
    for key, word in (("conical_surfaces", "cones"), ("toroidal_surfaces", "tori")):
        if want[key]:
            rep.check(got[key] >= want[key], kind, word, "%d exact, expected at least %d" % (got[key], want[key]))
    j.spline_check(rep, got, kind)


def round_faces_check(rep, kind, got, want):
    """One distinct cylinder for each [diameter, offset], and none left over."""
    middle = j.middle_of(got)
    left = [(c["diameter_mm"], float(np.linalg.norm(c["axis_point_mm"] - middle))) for c in got["round_faces"]]
    count, missing = len(left), []
    for d, o in want:
        near = [c for c in left if abs(c[0] - d) <= j.ROUND_FACE_MM and abs(c[1] - o) <= j.ROUND_FACE_MM]
        if near:
            left.remove(min(near, key=lambda c: abs(c[0] - d) + abs(c[1] - o)))
        else:
            missing.append((d, o))
    text = "%d distinct round faces, expected %d (limit %s mm)" % (count, len(want), j.ROUND_FACE_MM)
    for word, some in (("missing", missing), ("extra", left)):
        if some:
            text += "; %s: %s" % (word, ", ".join("%.4g mm at %.3f from the middle" % c for c in some))
    rep.check(not (missing or left), kind, "round axes", text)


def probe_check(rep, path, got, turn, gold, probe):
    """A line along gold's Z through at_xy, laid into the produced part's own frame."""
    from OCP.gp import gp_Dir, gp_Lin, gp_Pnt
    from OCP.IntCurvesFace import IntCurvesFace_ShapeIntersector
    if probe["along"] != "Z":
        raise ValueError("only probes along Z are known")
    x, y = probe["at_xy"]
    title = "along Z at X %g, Y %g" % (x, y)
    if turn is None:
        rep.line("INFO", "step", "probe", title + ": not judged, the sizes differ")
        return
    middle = j.middle_of(gold)
    start = turn.T @ (np.array([x, y, middle[2]]) - middle) + j.middle_of(got)
    hits = IntCurvesFace_ShapeIntersector()
    hits.Load(j.read_step(path), 1e-6)
    hits.Perform(gp_Lin(gp_Pnt(*start.tolist()), gp_Dir(*turn.T[:, 2].tolist())), -1e4, 1e4)
    found = "material" if hits.NbPnt() else "clear"
    rep.check(found == probe["expect"], "step", "probe", "%s: %s, expected %s" % (title, found, probe["expect"]))


def lay(got, gold, fixed, hole_d):
    """The turn that best brings the produced bodies onto gold's `fixed` ones: (turn, worst distance,
    fixed bodies with no produced one of their volume, produced bodies left over), or None when the
    sizes differ. The holes may have moved, so they and the centre of mass have no say in the turns."""
    def still(m):
        return {**m, "centre_of_mass_mm": j.middle_of(m),
                "round_faces": [c for c in m["round_faces"] if abs(c["diameter_mm"] - hole_d) > j.ROUND_FACE_MM]}
    tries = []
    for turn in j.turns(still(got), still(gold)):
        left, missing, worst = list(range(len(got["bodies"]))), 0, 0.0
        places = [turn @ (np.array(b["centre_of_mass_mm"]) - j.middle_of(got)) + j.middle_of(gold) for b in got["bodies"]]
        for want in fixed:
            near = {i: float(np.linalg.norm(places[i] - want["centre_of_mass_mm"])) for i in left
                    if abs(got["bodies"][i]["volume_mm3"] / want["volume_mm3"] - 1) <= j.STEP_VOLUME_REL}
            if near:
                i = min(near, key=near.get)
                left.remove(i)
                worst = max(worst, near[i])
            else:
                missing += 1
        # The tube and strips look the same from either end; the whole centre of mass settles which is which.
        tie = np.linalg.norm(turn @ np.array(j.offset_of(got)) - j.offset_of(gold))
        tries.append(((missing, round(worst, 4), tie), (turn, worst, missing, left)))
    return min(tries, key=lambda t: t[0])[1] if tries else None


def wire_holes(carrier, diameter, tube):
    """[point nearest the tube's axis, outward direction, distance between the axes] of each hole."""
    from OCP.BRep import BRep_Tool
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.TopAbs import TopAbs_FACE, TopAbs_VERTEX
    from OCP.TopoDS import TopoDS
    to_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face
    to_vertex = getattr(TopoDS, "Vertex_s", None) or TopoDS.Vertex
    q, t = np.array(tube["axis_point_mm"]), np.array(tube["axis_direction"])
    holes = []
    for face in j.unique(carrier, TopAbs_FACE):
        s = BRepAdaptor_Surface(to_face(face))
        if "Cylinder" not in str(s.GetType()) or abs(2 * s.Cylinder().Radius() - diameter) > j.ROUND_FACE_MM:
            continue
        p, d = j._xyz(s.Cylinder().Axis().Location()), j._xyz(s.Cylinder().Axis().Direction())
        across = d - np.dot(d, t) * t
        if np.linalg.norm(across) > SQUARE_SIN:  # else it runs along the tube and is nearest nowhere
            p = p + np.dot(q - p, across) / np.dot(across, across) * d
        gap = float(np.linalg.norm(np.cross(p - q, t)))
        for v in j.unique(face, TopAbs_VERTEX):
            out = d if np.dot(j._xyz(BRep_Tool.Pnt_s(to_vertex(v))) - p, d) > 0 else -d
            if not any(np.abs(np.r_[p - a, out - b]).max() < j.SAME_CYLINDER_MM for a, b, _ in holes):
                holes.append((p, out, gap))
    return holes


def shared_volume(a, b):
    from OCP.BRepAlgoAPI import BRepAlgoAPI_Common
    from OCP.BRepGProp import BRepGProp
    from OCP.GProp import GProp_GProps
    common, g = BRepAlgoAPI_Common(a, b), GProp_GProps()
    if not common.IsDone():
        raise ValueError("OpenCascade could not intersect two bodies")
    # The adaptive integrator, as judge_part.py uses: the default one reads a
    # curved B-spline solid about 1 % heavy.
    BRepGProp.VolumePropertiesGK_s(common.Shape(), g, 1e-9, False, True, True, False, False)
    return abs(g.Mass())


def passage_checks(rep, path, task, parts):
    """E04: the clear tube and the strips as in gold, and wire holes that nothing covers."""
    from OCP.BRepBuilderAPI import BRepBuilderAPI_Transform
    from OCP.BRepPrimAPI import BRepPrimAPI_MakeCylinder
    from OCP.TopAbs import TopAbs_SOLID
    from OCP.gp import gp_Ax2, gp_Dir, gp_Pnt, gp_Trsf
    gold, gold_carrier = parts[task["gold"]]["step"], parts[task["carrier"]["gold"]]["step"]
    try:
        shape = j.read_step(path)
        got = j.measure_shape(shape)
    except (ValueError, OSError) as e:
        rep.line("FAIL", "step", "readable", "%s: %s" % (path, e))
        return
    j.solid_check(rep, got)
    rep.check(got["body_count"] == task["bodies"], "step", "bodies", "%d, expected %d" % (got["body_count"], task["bodies"]))
    if got["body_count"] != task["bodies"]:
        rep.line("INFO", "step", "unchanged", "nothing more judged, the bodies cannot be told apart")
        return

    def unlike_carrier(b):
        return abs(b["volume_mm3"] - gold_carrier["volume_mm3"])
    fixed = sorted(gold["bodies"], key=unlike_carrier)[1:]
    laid = lay(got, gold, fixed, task["holes"]["diameter_mm"])
    if laid is None:
        rep.line("FAIL", "step", "unchanged", "overall size %s mm, gold %s: nothing more judged"
                 % (j.fmt(j.size_of(got)), j.fmt(j.size_of(gold))))
        return
    turn, worst, missing, left = laid
    rep.check(not missing and worst <= j.STEP_PLACE_MM, "step", "unchanged",
              "clear tube and strips: %d of %d have gold's volume (limit %.2f %%), worst centre of mass off by %.4f mm (limit %s)"
              % (len(fixed) - missing, len(fixed), j.STEP_VOLUME_REL * 100, worst, j.STEP_PLACE_MM))

    # From here on everything is in gold's frame.
    to_gold, shift = gp_Trsf(), j.middle_of(gold) - turn @ j.middle_of(got)
    to_gold.SetValues(*(float(x) for x in np.c_[turn, shift].ravel()))
    solids = [BRepBuilderAPI_Transform(s, to_gold).Shape() for s in j.unique(shape, TopAbs_SOLID)]
    mine = min(left, key=lambda i: unlike_carrier(got["bodies"][i]))
    carrier = j.measure_shape(solids[mine])
    have, want = sorted(j.size_of(carrier)), sorted(j.size_of(gold_carrier))
    off = max(abs(a - b) for a, b in zip(have, want))
    rep.check(off <= j.STEP_SIZE_MM, "step", "carrier size", "%s mm, gold %s, worst side off by %.4f mm (limit %s)"
              % (j.fmt(have), j.fmt(want), off, j.STEP_SIZE_MM))
    rel, limit = carrier["volume_mm3"] / gold_carrier["volume_mm3"] - 1, task["carrier"]["volume_rel"]
    rep.check(abs(rel) <= limit, "step", "carrier vol", "%.3f mm3, gold %.3f, off by %+.4f %% (limit %.2f %%)"
              % (carrier["volume_mm3"], gold_carrier["volume_mm3"], rel * 100, limit * 100))

    tube = gold["round_faces"][0]  # the widest: the outside of the clear tube
    holes = wire_holes(solids[mine], task["holes"]["diameter_mm"], tube)
    good = [(p, out) for p, out, gap in holes
            if gap <= j.ROUND_FACE_MM and abs(np.dot(out, tube["axis_direction"])) <= SQUARE_SIN]
    count = task["holes"]["count"]
    rep.check(len(holes) == len(good) == count, "step", "wire holes",
              "%d of %g mm in the carrier, expected %d; %d cross the tube's axis (limit %s mm) square to it"
              % (len(holes), task["holes"]["diameter_mm"], count, len(good), j.ROUND_FACE_MM))
    if not good:
        rep.line("INFO", "step", "way out", "not judged, no such hole")
        return
    way, blocked = task["passage"], []
    for p, out in good:
        start = gp_Pnt(*(p + way["from_axis_mm"][0] * out).tolist())
        pin = BRepPrimAPI_MakeCylinder(gp_Ax2(start, gp_Dir(*out.tolist())), way["diameter_mm"] / 2,
                                       way["from_axis_mm"][1] - way["from_axis_mm"][0]).Shape()
        for i, solid in enumerate(solids):
            shared = shared_volume(pin, solid)
            if shared >= way["max_shared_mm3"]:
                blocked.append("at (%s) toward (%s): %.3f mm3 in %s" % (
                    ", ".join("%.3f" % (x + 0.0) for x in np.round(p, 3)), ", ".join("%.2f" % (x + 0.0) for x in np.round(out, 2)),
                    shared, "the carrier" if i == mine else "a body of %.0f mm3" % got["bodies"][i]["volume_mm3"]))
    rep.check(not blocked, "step", "way out", "a %g mm pin from %g to %g mm off the tube's axis, %d holes (limit %s mm3 in any body)%s"
              % (way["diameter_mm"], *way["from_axis_mm"], len(good), way["max_shared_mm3"], "".join("; " + b for b in blocked)))


def gold_variant_checks(rep, path, task, gold):
    got, turn = j.judge_step(rep, path, gold)
    rep.now = 3
    if not task.get("probes"):
        rep.line("PASS", "step", "probe", "this task has none")
    for probe in task.get("probes", []) if got else []:
        probe_check(rep, path, got, turn, gold["step"], probe)


def main():
    tasks = json.load(open(EXPECTED))["tasks"]
    ap = argparse.ArgumentParser(description="Judge the STEP file made for one agent task.")
    ap.add_argument("--task", required=True, help="task id in agent-tasks/expected.json")
    ap.add_argument("--step", required=True)
    ap.add_argument("--edit-step", help="the part after the task's named edit (T tasks only; without it condition 4 fails)")
    a = ap.parse_args()
    ids = [t for t in tasks if a.task in (t, t.split("-")[0])]
    if not ids:
        ap.error("unknown task %r; known: %s" % (a.task, ", ".join(tasks)))
    task = tasks[ids[0]]
    if a.edit_step and "edit" not in task:
        ap.error("%s has no edit block, so --edit-step does not apply" % ids[0])
    try:
        import OCP  # noqa: F401
    except ImportError:
        print("judge: this Python has no OCP (OpenCascade); run judge.sh", file=sys.stderr)
        return 2
    # OpenCascade prints from C++ when it likes: keep standard output for the JSON alone.
    sys.stdout.flush()
    out = os.fdopen(os.dup(1), "w")
    os.dup2(2, 1)

    if "passage" in task:
        rep, harness = TaskReport(E04_CONDITIONS), [1, 3]
        rep.attempt("step", passage_checks, a.step, task, json.load(open(j.METRICS))["parts"])
    elif "gold_variant" in task:
        rep, harness = TaskReport(E_CONDITIONS), [1, 4, 5]
        rep.attempt("step", gold_variant_checks, a.step, task, json.load(open(j.METRICS))["variants"][task["gold_variant"]])
    else:
        rep, harness = TaskReport(T_CONDITIONS), [1, 5]
        rep.attempt("step", expected_checks, "step", a.step, task, 2, 3)
        rep.now = 4
        if a.edit_step:
            rep.attempt("edit", expected_checks, "edit", a.edit_step, {**task, **task["edit"]}, 4, 4)
        else:
            rep.line("FAIL", "edit", "follow-up", "no --edit-step given, so the follow-up change was not made")
    result = rep.result(ids[0], harness)
    print("%s: %s" % (ids[0], "PASSED" if result["verdict"] == "pass" else "FAILED on condition %s" % ", ".join(
        str(c["condition"]) for c in result["conditions"] if c["verdict"] == "fail")), file=sys.stderr, flush=True)
    json.dump(result, out, indent=1)
    out.write("\n")
    out.close()
    return 0 if result["verdict"] == "pass" else 1


if __name__ == "__main__":
    sys.exit(main())
