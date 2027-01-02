#!/bin/sh
# Thin wrapper round the judge's Python programs. Runs them on the Python and packages pinned here and in
# requirements.txt, from uv's cache and offline (README.md says how to fill the cache on a new machine).
#   judge.sh --gold <part> [--step f] [--stl f] [--threemf f]    judge one part
#   judge.sh --task <id> --step f [--edit-step f]                judge one agent task; JSON on stdout (judge_task.py)
#   judge.sh --eval <case> --step f [--edit-step f]              the same for one case of evals/
#   judge.sh --selftest                                          every gold part, control and task shape
#   judge.sh --metrics                                           rebuild metrics.json from the gold files
#   judge.sh --gold-meshes                                       remake the committed gold meshes with the CAD worker
#   judge.sh --coarsen <folder>                                  make the gold STL files there, to look at
#   judge.sh --controls <folder>                                 make the control files there, to look at
#   judge.sh --against <step> [--stl f] [--threemf f]            judge meshes of any other solid
#   judge.sh --faces <step> [--at '[[x,y,z],...]']               where its flat faces are and which way they face (step_faces.py)
# The gold STL files (all but led.stl) and the controls are not committed: --selftest makes them in a temporary
# folder each time, and --metrics does the same for the STL files.
# Set JUDGE_PYTHON to use another Python that has OCP and numpy; SLICER and OPENSCAD to move those.
here=$(cd "$(dirname "$0")" && pwd)
py() {
  if [ -n "$JUDGE_PYTHON" ]; then "$JUDGE_PYTHON" -B "$@"
  else uv run --offline --no-project --python 3.14.2 --with-requirements "$here/requirements.txt" python -B "$@"; fi
}
case "$1" in
  --metrics) py "$here/make_metrics.py" ;;
  --gold-meshes) py "$here/gold_meshes.py" ;;
  --coarsen) shift; py "$here/coarsen_meshes.py" "$@" ;;
  --controls) shift; py "$here/control/make_controls.py" "$@" ;;
  --task|--task=*) py "$here/judge_task.py" "$@" ;;
  --eval) py "$here/evals/judge_eval.py" "$@" ;;
  --faces) py "$here/step_faces.py" "$@" ;;
  --selftest) py "$here/selftest.py" ;;
  *) py "$here/judge_part.py" "$@" ;;
esac
