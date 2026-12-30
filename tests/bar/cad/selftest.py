#!/usr/bin/env python3
"""Judge every gold part (must pass) and every control (must fail on the named check).

Run: judge.sh --selftest. The gold STL files and the controls are made first, in a temporary folder,
by coarsen_meshes.py and control/make_controls.py. Also rebuilds the parts from lit-rocket/brief.md there
with rebuild_from_brief.py, which shares nothing with the gold files, and judges those (must pass). Then
the agent tasks: agent-tasks/build_shapes.py builds each T task and its edit (must pass judge_task.py)
and four wrong ones (must fail), and the gold variants stand in for E01 to E03. E04 is tried on the gold
assembly (must fail), on three good fixes and on two bad ones. Last, right parts whose follow-up is
missing, unreadable or wrong: condition 4 must fail and the others must still pass.

The wrong builds of the agent tasks must fail exactly the checks listed for them, read from
judge_task.py's JSON, so each is given a right follow-up unless the follow-up is what is wrong.
"""
import atexit
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

import judge_part as j

sys.path[1:1] = [os.path.join(os.path.dirname(os.path.abspath(__file__)), d) for d in ("agent-tasks", "lit-rocket")]
import build_shapes  # noqa: E402
import rebuild_from_brief as brief  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
GOLD = os.path.dirname(j.METRICS)
ONLY = "only "  # in front of a check's name: no other check may fail
CONTROLS = [("carrier", "--step", "carrier-faceted.step", "round faces"),
            ("sled", "--stl", "sled-scaled-1.01.stl", "size"),
            ("carrier", "--step", "carrier-missing-wire-hole.step", "round faces"),
            ("carrier", "--stl", "carrier-missing-wire-hole.stl", "holes"),
            ("led", "--stl", "led-missing-triangle.stl", "manifold"),
            ("carrier", "--stl", "carrier-gridded.stl", ONLY + "density"),
            ("carrier", "--stl", "carrier-too-fine.stl", ONLY + "density"),
            ("led", "--step", "led-as-splines.step", "b-splines"),
            ("sled", "--step", "sled-switch-hole-moved.step", ONLY + "round axes"),
            ("carrier", "--step", "carrier-wire-hole-moved.step", ONLY + "round axes")]
# The gold meshes that are committed are another program's, kept as it wrote them. They are right parts, but
# with grids the judge refuses, and one is coarser than it allows: `gold meshes` are judged apart.
GOLD_MESHES = [("sled", "--threemf", "sled.3mf", ONLY + "density"),
               ("led", "--stl", "led.stl", ONLY + "density"),
               ("light-strip", "--threemf", "light-strip.3mf", ONLY + "density, volume"),
               ("carrier", "--threemf", "carrier.3mf", ONLY + "density"),
               ("light-assembly", "--threemf", "light-assembly.3mf", ONLY + "density, each body")]
summary, wrong = [], 0


def run(title, program, *args):
    print("\n=== %s" % title, flush=True)
    return subprocess.run([sys.executable, "-B", os.path.join(HERE, program), *args], capture_output=True, text=True)


def show(text):
    """The record is committed: keep this machine's folders out of it."""
    print(text.replace(tmp, "<tmp>").replace(HERE, ".").rstrip())


def note(ok, title, text):
    global wrong
    wrong += not ok
    summary.append("%-5s %-58s %s" % ("ok" if ok else "WRONG", title, text))


def judge(title, part, files, must_fail=None):
    r = run(title, "judge_part.py", "--gold", part, *files)
    show(r.stdout + r.stderr)
    if must_fail:
        failed = [f.strip() for f in re.findall(r"^FAIL {4}.{4} (.{12})", r.stdout, re.M)]
        name = must_fail.removeprefix(ONLY)
        ok = r.returncode == 1 and (set(failed) == set(name.split(", ")) if must_fail != name else name in failed)
    else:
        ok = r.returncode == 0
    note(ok, title, "exit %d, wanted %s" % (r.returncode, "1 on '%s'" % must_fail if must_fail else 0))


def judge_task(title, task, step_file, edit_file=None, must_fail=None):
    """`must_fail` is {pass condition: the checks that fail in it}. Every other condition must pass."""
    want = must_fail or {}
    r = run(title, "judge_task.py", "--task", task, "--step", step_file, *(["--edit-step", edit_file] if edit_file else []))
    show(r.stderr)
    try:
        got = json.loads(r.stdout)
        failed = {c["condition"]: {x["check"] for x in c["checks"] if x["verdict"] == "fail"}
                  for c in got["conditions"] if c["verdict"] == "fail"}
        judged = [c["condition"] for c in got["conditions"]]
        full = next(t for t in tasks if t.split("-")[0] == task.split("-")[0])
        ok = (failed == want and r.returncode == bool(want) and got["verdict"] == ("fail" if want else "pass") and got["task"] == full
              and judged == ([2] if full.startswith("E04") else [2, 3] if full[0] == "E" else [2, 3, 4]))
    except (ValueError, KeyError) as e:
        failed, ok = "no usable JSON (%s)" % e, False

    def words(f):
        return "; ".join("%d on %s" % (n, ", ".join(sorted(c))) for n, c in f.items()) if isinstance(f, dict) and f else f or "nothing"
    note(ok, title, "failed %s, wanted %s" % (words(failed), words(want)))


def files_for(name, *folders, but=()):
    found = ((flag, os.path.join(folder, name + ext)) for flag, ext in
             (("--step", ".step"), ("--stl", ".stl"), ("--threemf", ".3mf")) for folder in folders)
    return [x for flag, path in found if os.path.exists(path) and os.path.basename(path) not in but for x in (flag, path)]


tmp = tempfile.mkdtemp()
atexit.register(shutil.rmtree, tmp)
meshes, controls = os.path.join(tmp, "meshes"), os.path.join(tmp, "controls")
for program, folder in (("coarsen_meshes.py", meshes), (os.path.join("control", "make_controls.py"), controls)):
    subprocess.run([sys.executable, "-B", os.path.join(HERE, program), folder], check=True, stdout=subprocess.DEVNULL)
metrics = json.load(open(j.METRICS))
tasks = json.load(open(os.path.join(HERE, "agent-tasks", "expected.json")))["tasks"]
for part in metrics["parts"]:
    judge("gold " + part, part, files_for(part, GOLD, meshes, but=[m[2] for m in GOLD_MESHES]))
for part, flag, name, check in GOLD_MESHES:
    judge("gold mesh " + name, part, [flag, os.path.join(GOLD, name)], check)
# The tube320 variant has a STEP only, so only STEP files can be judged against it.
for part in metrics["variants"]:
    judge("gold variant " + part, part, files_for(part, os.path.join(GOLD, "variants"), os.path.join(meshes, "variants")))
for part, flag, name, check in CONTROLS:
    judge("control " + name, part, [flag, os.path.join(controls, name)], check)
subprocess.run([sys.executable, "-B", os.path.join(HERE, "lit-rocket", "rebuild_from_brief.py"), tmp],
               check=True, stdout=subprocess.DEVNULL)
for part in metrics["parts"]:
    judge("rebuilt from the brief: " + part, part, files_for(part, tmp))


def step(name, shape):
    path = os.path.join(tmp, name + ".step")
    with j.quiet():
        writer = brief.STEPControl_Writer()
        writer.Transfer(shape, brief.STEPControl_AsIs)
        writer.Write(path)
    return path


# Other axes, another origin, another clocking: still the same part.
moved = build_shapes.elsewhere(j.read_step(os.path.join(GOLD, "sled.step")))
judge("gold sled built along other axes", "sled", ["--step", step("sled-moved", moved)])
clocked = brief.turn(j.read_step(os.path.join(GOLD, "light-assembly.step")), brief.X, 37)
judge("gold light-assembly turned 37 degrees about its axis", "light-assembly", ["--step", step("clocked", clocked)])

right = {}  # task: its right part and right follow-up
for task, (shape, edited) in build_shapes.shapes().items():
    right[task] = step(task, shape), step(task + "-edit", build_shapes.elsewhere(edited))
    judge_task("task %s and its edit" % task, task, *right[task])
for k, (task, what, shape, failing) in enumerate(build_shapes.wrong_shapes()):
    judge_task("task %s with %s" % (task, what), task, step("%s-wrong-%d" % (task, k), shape), right[task][1], failing)
for task in (t for t in tasks if "gold_variant" in tasks[t]):
    name = tasks[task]["gold_variant"]
    judge_task("task %s with gold variant" % task, task, os.path.join(GOLD, "variants", name + ".step"))
    gold = metrics["variants"][name]["step"]
    rel = gold["volume_mm3"] / tasks[task]["volume_mm3"] - 1
    size = max(abs(a - b) for a, b in zip(sorted(j.size_of(gold)), tasks[task]["size_mm_sorted"]))
    note(abs(rel) <= j.STEP_VOLUME_REL and size <= j.STEP_SIZE_MM, name + " against expected.json",
         "volume off by %+.6f %%, size by %.4f mm" % (rel * 100, size))
moved = build_shapes.elsewhere(j.read_step(os.path.join(GOLD, "variants", "sled-switch-10.step")))
judge_task("task E03 built along other axes", "E03", step("E03-moved", moved))
for task, failing in (("E01", {2: {"volume", "size"}}), ("E02", {2: {"volume", "placement"}, 3: {"probe"}}),
                      ("E03", {2: {"round axes"}, 3: {"probe"}})):
    judge_task("task %s with the unedited sled" % task, task, os.path.join(GOLD, "sled.step"), must_fail=failing)
judge_task("task E04 with the gold light-assembly", "E04", os.path.join(GOLD, "light-assembly.step"), must_fail={2: {"way out"}})
for k, (what, shape, check) in enumerate(build_shapes.wire_hole_fixes()):
    judge_task("task E04: " + what, "E04", step("E04-%d" % k, shape), must_fail={2: {check}} if check else None)

judge_task("task T01 with no follow-up", "T01", right["T01"][0], must_fail={4: {"follow-up"}})
not_step = os.path.join(tmp, "not-a-step.step")
with open(not_step, "w") as fh:
    fh.write("this is not a STEP file\n")
judge_task("task T01 with an unreadable follow-up", "T01", right["T01"][0], not_step, {4: {"readable"}})
judge_task("task T08 with the follow-up's pitch left at 20", "T08", right["T08"][0],
           step("T08-half-edit", build_shapes.rail(count=4)), {4: {"round axes"}})
print("\n=== summary")
print("\n".join(summary))
print("SELF-TEST %s: %d checks, %d wrong" % ("FAILED" if wrong else "PASSED", len(summary), wrong))
sys.exit(1 if wrong else 0)
