#!/bin/sh
# Thin wrapper round the judge's Python programs. Runs them on the Python and packages pinned here and in
# requirements.txt, from uv's cache and offline (README.md says how to fill the cache on a new machine).
#   judge.sh --gold <part> [--step f] [--stl f] [--threemf f]    judge one part
#   judge.sh --task <id> --step f [--edit-step f]                judge one agent task; JSON on stdout (judge_task.py)
#   judge.sh --selftest                                          every gold part, control and task shape
#   judge.sh --metrics                                           rebuild metrics.json from the gold files
#   judge.sh --coarsen                                           remake the gold STL files from the STEP files
#   judge.sh --controls                                          remake the bad files in control/
# Set JUDGE_PYTHON to use another Python that has OCP and numpy; SLICER and OPENSCAD to move those.
here=$(cd "$(dirname "$0")" && pwd)
py() {
  if [ -n "$JUDGE_PYTHON" ]; then "$JUDGE_PYTHON" -B "$@"
  else uv run --offline --no-project --python 3.14.2 --with-requirements "$here/requirements.txt" python -B "$@"; fi
}
case "$1" in
  --metrics) py "$here/make_metrics.py" ;;
  --coarsen) py "$here/coarsen_meshes.py" ;;
  --controls) py "$here/control/make_controls.py" ;;
  --task|--task=*) py "$here/judge_task.py" "$@" ;;
  --selftest) py "$here/selftest.py" ;;
  *) py "$here/judge_part.py" "$@" ;;
esac
