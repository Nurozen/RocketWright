#!/usr/bin/env python3
"""Judge the STEP file made for one eval case. Run it as `../judge.sh --eval <case> --step f [--edit-step f]`.

The same judge as for the held-out tasks (judge_task.py), given this suite's expected.json."""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import judge_task  # noqa: E402

judge_task.EXPECTED = os.path.join(HERE, "expected.json")
sys.argv[1:] = ["--task" if a == "--eval" else a for a in sys.argv[1:]]
sys.exit(judge_task.main())
