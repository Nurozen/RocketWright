# Gold parts: lit rocket

1. Reference parts for `../../lit-rocket/brief.md`: `sled`, `led`, `light-strip`, `carrier` and `light-assembly` (clear tube, carrier, four strips).
2. Each has `.step` (exact) and one or two `.png`; all but `led` have `.3mf`. The trial exported no LED 3MF. `led.stl` is the only
   STL file committed; see 5.
3. `variants/` holds one-change variants. From the brief: `sled-L170` (sled length 170), `light-strip-n12` (12 LEDs per
   strip), `light-assembly-tube320` (clear tube 320). For the agent tasks: `sled-walls-24` (battery walls 24 tall),
   `sled-third-slot` (a third 12 x 3 strap slot at X 113, Y 0), `sled-switch-10` (switch hole at X 10). And
   `carrier-wirehole-20` (the four wire holes 20 from the end).
4. Made by the SolidCraft 0.77.0 command-line tool, commit `9f5429a56d39794717010ffa9141cbd9dfb0bf26`, in a trial whose scripts, saved designs and `log.md` are not in this repository.
5. The STEP and 3MF files and `led.stl` of the five parts are unedited copies of the trial's `exports/`; the PNG files are too,
   recompressed without loss. The other STL files that `metrics.json` names are made from the STEP files, with fewer triangles
   than the trial's, whenever `--selftest` or `--metrics` runs. To look at them: `../../judge.sh --coarsen <folder>`.
   The variants' STEP files were re-exported with the same tool from its saved designs:
   `solidcraft-cli run <design.sc> --param 'wall_h=24 mm'` (or `sw_x=10 mm`, `wire_x=20 mm`) `--out <file>`. The third slot has no
   parameter; it is `solidcraft-cli run variants/sled-third-slot.script.json --in a_sled.sc --out <file>`.
6. `metrics.json` holds the numbers, measured again from these files, with the file behind each one and any difference from the trial's own.
   `round_faces` lists each part's distinct cylinders: diameter, and the axis by its direction and its point nearest the
   middle of the bounding box. The judge needs the same set, within 0.02 mm, in any orientation that fits the box.
7. Millimetres. X runs along the rocket. Variants have no images. Mesh volumes differ from the STEP by up to 0.24 %; the STEP is the reference.
   The committed meshes (the 3MF files and `led.stl`) fail the judge's limit on density, and the strips in two of them the one on volume
   too; `--selftest` expects that. They are right parts with needless triangles, not something to copy.
8. Judge a part: `../../judge.sh --gold carrier --step my.step --stl my.stl --threemf my.3mf`.
9. Judge an agent task: `../../judge.sh --task T02 --step my.step --edit-step my-edited.step`.
10. Rerun the self-test: `../../judge.sh --selftest` (about 5 minutes on an idle machine). The last run is in `../../judge-selftest.txt`.
11. Rebuild the numbers after changing a gold file: `../../judge.sh --metrics`.
