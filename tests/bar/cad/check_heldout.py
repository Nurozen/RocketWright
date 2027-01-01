#!/usr/bin/env python3
"""Fail when a prompt or an expected value of the held-out agent tasks has leaked to where an agent,
or the person who writes its instructions, would read it.

  python3 tests/bar/cad/check_heldout.py              look through the repository
  python3 tests/bar/cad/check_heldout.py --selftest   plant leaks in a temporary copy of the layout

Needs only the standard library. A leak is one of:
- PHRASE_WORDS words in a row from a prompt of agent-tasks/tasks.md, or NUMBER_PHRASE_WORDS in a row
  with at least two numbers among them. Case, punctuation, line breaks and comment marks are ignored.
- an expected value of agent-tasks/expected.json written with at least DIGITS significant digits,
  exact or rounded. Values the build brief states are left out: every bar agent is given the brief.
- an eval case with the box and nearly the volume of a held-out task, before or after its follow-up change.
Shorter matches ("a parameter called height", "63 mm") are ordinary words here and prove nothing.
Exit status: 0 clean, 1 a leak, 2 the check could not run.
"""
import argparse
import json
import os
import re
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
EVALS = "tests/bar/cad/evals"
# What an agent is told (docs, tool descriptions, the examples of part_help, the app's instructions, the skills of
# this repository), and what is written beside the tasks and is not the tasks: the evals, the runner and the rocket
# they start from.
PLACES = ["docs", "crates/rw-api/src", "app/apps/server/src/lecturn", "crates/rw-part/src", EVALS, "scripts/bar", "fixtures/night-launch",
          ".claude"]
# Two solids of one box whose volumes are this near are one shape for this check.
SAME_SHAPE_REL = 0.005
PHRASE_WORDS = 8
NUMBER_PHRASE_WORDS = 6
DIGITS = 5
WORD = re.compile(r"\d+(?:\.\d+)?|[a-z]+")
# 9915.6518, also as 9,915.6518 or 9_915.6518; not a piece of a longer number, name or version.
NUMBER = re.compile(r"(?<![\w.,])\d{1,3}(?:[,_]\d{3})+(?:\.\d+)?(?![\w]|\.\d)|(?<![\w.])\d+(?:\.\d+)?(?![\w]|\.\d)")


def words(text):
    """[(word, offset)]. An escaped line break in a string literal is a break, not the letter n."""
    text = re.sub(r"\\[nrt]", "  ", text.lower())
    return [(m.group(), m.start()) for m in WORD.finditer(text)]


def phrases(tokens):
    """{phrase: offset} of every run of words long enough, or numeric enough, to be told apart."""
    found = {}
    for size in (PHRASE_WORDS, NUMBER_PHRASE_WORDS):
        for i in range(len(tokens) - size + 1):
            run = tokens[i:i + size]
            if size == PHRASE_WORDS or sum(w[0][0].isdigit() for w in run) >= 2:
                found.setdefault(" ".join(w for w, _ in run), run[0][1])
    return found


def digits(number):
    return len(number.replace(".", "").strip("0") if "." in number else number.strip("0"))


def numbers_in(value):
    if isinstance(value, dict):
        value = list(value.values())
    if isinstance(value, list):
        for v in value:
            yield from numbers_in(v)
    elif isinstance(value, (int, float)) and not isinstance(value, bool):
        yield value


def secrets():
    tasks = open(os.path.join(HERE, "agent-tasks", "tasks.md"), encoding="utf-8").read()
    rows = re.findall(r"^\| ([TE]\d\d-[\w-]+) \| (.+) \|$", tasks, re.M)
    expected = json.load(open(os.path.join(HERE, "agent-tasks", "expected.json"), encoding="utf-8"))["tasks"]
    if sorted(t for t, _ in rows) != sorted(expected):
        raise ValueError("tasks.md and expected.json do not list the same tasks")
    lead = re.findall(r"^> (.+)$", tasks, re.M)
    if len(lead) != 1:
        raise ValueError("tasks.md no longer has its one quoted lead sentence")
    known = {}
    for task, prompt in [("every T task", lead[0]), *rows]:
        for phrase in phrases(words(prompt)):
            known.setdefault(phrase, task)
    brief = open(os.path.join(HERE, "lit-rocket", "brief.md"), encoding="utf-8").read()
    public = [m.group() for m in NUMBER.finditer(brief)]
    values = {}
    for task, want in expected.items():
        for v in numbers_in(want):
            if digits(repr(v)) >= DIGITS and not any(digits(p) >= DIGITS and same(p, v) for p in public):
                values.setdefault(v, task)
    return known, values


def same(written, value):
    """The written number is `value`, exact or rounded to the places it is written with."""
    places = len(written.partition(".")[2])
    return abs(float(written) - value) <= 0.5 * 10 ** -places + 1e-9


def leaks(text, known, values):
    """[(offset, what)]"""
    found, tokens = [], words(text)
    hits = sorted((at, phrase) for phrase, at in phrases(tokens).items() if phrase in known)
    seen = set()
    for at, phrase in hits:  # one line for each task, not one for each overlapping run of words
        if known[phrase] not in seen:
            seen.add(known[phrase])
            found.append((at, 'prompt of %s: "%s"' % (known[phrase], phrase)))
    for m in NUMBER.finditer(text):
        written = re.sub("[,_]", "", m.group())
        if digits(written) >= DIGITS:
            found += [(m.start(), "expected value of %s: %s" % (task, m.group())) for v, task in values.items() if same(written, v)]
    return found


def solids(tasks):
    """[(task, sorted size, volume)], each task as made and after its follow-up."""
    return [(task, sorted(s["size_mm_sorted"]), s["volume_mm3"]) for task, want in tasks.items()
            for s in (want, want.get("edit")) if s and "size_mm_sorted" in s]


def held_out_solids():
    return solids(json.load(open(os.path.join(HERE, "agent-tasks", "expected.json"), encoding="utf-8"))["tasks"])


def shared_shapes(root):
    path = os.path.join(root, EVALS, "expected.json")
    if not os.path.exists(path):
        raise ValueError("%s is gone: the evals' shapes cannot be compared" % EVALS)
    mine = solids(json.load(open(path, encoding="utf-8"))["tasks"])
    return sorted({"%s: %s has the shape of %s" % (os.path.join(EVALS, "expected.json"), case, task)
                   for case, size, volume in mine for task, other, theirs in held_out_solids()
                   if max(abs(a - b) for a, b in zip(size, other)) < 0.05 and abs(volume / theirs - 1) < SAME_SHAPE_REL})


def scan(root, known, values):
    """(files read, [message])"""
    count, messages = 0, []
    for place in PLACES:
        top = os.path.join(root, place)
        if not os.path.isdir(top):
            raise ValueError("%s is gone: tell this check where its text went" % place)
        for folder, dirs, names in os.walk(top):
            dirs[:] = sorted(d for d in dirs if d not in ("node_modules", "__pycache__"))
            for name in sorted(names):
                path = os.path.join(folder, name)
                raw = open(path, "rb").read()
                if b"\0" in raw:
                    continue  # an image or another binary
                text = raw.decode("utf-8", "replace")
                count += 1
                messages += ["%s:%d: %s" % (os.path.relpath(path, root), text.count("\n", 0, at) + 1, what)
                             for at, what in leaks(text, known, values)]
    return count, messages + shared_shapes(root)


def selftest(known, values):
    """Each planted leak must be found, alone and where it was put; the harmless text must not be."""
    harmless = ("The height is a parameter called `height`. A ring 63 mm outside, 5 mm thick. Volume 1234.5678 mm^3.\n"
                "The gold sled holds 48,731.119 mm^3 of plastic.\n")
    cases = [
        ("nothing planted", "docs/a.md", "", None),
        ("a prompt in a Rust doc comment, wrapped", PLACES[1] + "/tools.rs",
         "/// Example: a hexagonal standoff, 8 mm\n/// across the flats, 12 mm tall, with a hole.\n", "T06"),
        ("a prompt in a string literal", PLACES[2] + "/registration.ts",
         '"Make the battery\\nwalls on the sled " +\n  "24 mm tall."', "E01"),
        ("a rounded volume", "docs/a.md", "The part comes to 9,491.54 mm^3.\n", "T02"),
        ("an exact offset in an eval", EVALS + "/case.json", '{"offset": 22.3607}\n', "T10"),
        ("a prompt in the runner", "scripts/bar/cad.ts", "// a flat bar 100 by 20 mm, 4 mm thick, with\n// five 5 mm holes\n", "T08"),
        ("a prompt in a skill", ".claude/skills/cad/SKILL.md", "Say it so: make the battery walls on the sled 24 mm tall.\n", "E01"),
    ]
    # An eval that makes a held-out solid, in words and numbers of its own.
    task, size, volume = next(s for s in held_out_solids() if s[0].startswith("T04"))
    copied = {"tasks": {"tray": {"size_mm_sorted": [round(x) for x in size], "volume_mm3": round(volume * 1.001, 1)}}}
    cases.append(("an eval with a task's shape", EVALS + "/expected.json", json.dumps(copied), "T04"))
    wrong = 0
    for title, path, planted, task in cases:
        with tempfile.TemporaryDirectory() as root:
            for place in PLACES:
                os.makedirs(os.path.join(root, place))
                with open(os.path.join(root, place, "harmless.md"), "w", encoding="utf-8") as fh:
                    fh.write(harmless)
            with open(os.path.join(root, EVALS, "expected.json"), "w", encoding="utf-8") as fh:
                fh.write('{"tasks": {"other": {"size_mm_sorted": [1, 2, 3], "volume_mm3": 6}}}')
            os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
            with open(os.path.join(root, path), "w", encoding="utf-8") as fh:
                fh.write(planted if path.endswith("expected.json") else harmless + planted)
            _, found = scan(root, known, values)
        ok = not found if task is None else len(found) == 1 and found[0].startswith(path + ":") and task in found[0]
        wrong += not ok
        print("%-5s %-42s %s" % ("ok" if ok else "WRONG", title, "; ".join(found) or "nothing found"))
    print("SELF-TEST %s: %d cases, %d wrong" % ("FAILED" if wrong else "PASSED", len(cases), wrong))
    return 1 if wrong else 0


def main():
    ap = argparse.ArgumentParser(description="Look for leaks of the held-out agent tasks.")
    ap.add_argument("--selftest", action="store_true", help="plant leaks and check that each is found")
    a = ap.parse_args()
    try:
        known, values = secrets()
        if a.selftest:
            return selftest(known, values)
        count, messages = scan(REPO, known, values)
    except (OSError, ValueError, KeyError) as e:
        print("check_heldout: %s" % e, file=sys.stderr)
        return 2
    for m in messages:
        print(m)
    print("held-out tasks: %s in %d files (%d phrases and %d values looked for)"
          % ("%d LEAKS" % len(messages) if messages else "no leak", count, len(known), len(values)))
    return 1 if messages else 0


if __name__ == "__main__":
    sys.exit(main())
