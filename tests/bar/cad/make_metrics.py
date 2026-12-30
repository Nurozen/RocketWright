#!/usr/bin/env python3
"""Rebuild gold/lit-rocket/metrics.json from the gold files. Run: judge.sh --metrics

Measurements come from the files, through judge_part.py. The `trial_log` numbers are copied from
the trial's log.md, occ_judge.txt and judge.txt (for the LATER variants, from the tool's own report)
and are kept only for comparison. The STL files are made here, coarser (coarsen_meshes.py), all but
the LED's, so the trial's STL volumes are recorded but compared only for the LED.
"""
import json
import os
import sys
import tempfile

import coarsen_meshes
import judge_part as j

GOLD = os.path.dirname(j.METRICS)
MESHES = tempfile.TemporaryDirectory()  # the gold STL files that are not committed
PC, PETG, STRIP = 1200.0, 1270.0, 0.03  # kg/m3, kg/m3, kg per metre of strip with its LEDs
OCC_STEP = "OpenCascade 8.0.1 through judge_part.py measure_step (adaptive volume integration)"
OWN_MESH = "judge_part.py measure_mesh (signed tetrahedra, double precision)"
LOG = "solidcraft-trial/"  # not in this repository
# volume, box min, box max, centre of mass, faces, cylinder faces as SolidCraft reported them,
# then the volumes that the trial's occ_judge.txt and judge.txt (slicer, STL) hold.
TRIAL = {
    "sled": (48731.11908045554, [0, -29, -13], [150, 29, 20], None, 47, None, 48731.1191, 48734.871094),
    "led": (82.26017763138451, [0, -5, 0], [16.6, 5, 1.9], [8.3, 0, 0.47904448], 13, 1, 82.2602, 82.270195),
    "light-strip": (1316.162842102152, [0, -5, 0], [265.6, 5, 1.9], [132.8, 0, 0.47904448], 118, 16, 1316.1628, 1319.251221),
    "carrier": (42410.66369835474, [0, -18.27457249841977, -18.27457249841977],
                [280, 18.27457249841977, 18.27457249841977], [140.27970437, 0, 0], 15, 9, 42410.5924, 42435.304688),
    "light-assembly": (138860.041837, [0, -33, -33], [300, 33, 33], None, None, None, 138859.9698, 138899.328125),
    "sled-L170": (54471.98717683518, [0, -29, -13], [170, 29, 20], [89.49679170500868, 0, -2.5536194], 47, 19, None, None),
    "light-strip-n12": (987.1221315766138, [0, -5, 0], [199.2, 5, 1.9], [99.6, 0, 0.47904448], 90, 12, None, None),
    "light-assembly-tube320": (144939.02362190365, [0, -33, -33], [320, 33, 33], None, None, None, None, None),
    "sled-walls-24": (49851.11908045553, [0, -29, -13], [150, 29, 24], [79.7702597365926, 0, -1.8391020039927515], 47, 19, None, None),
    "sled-third-slot": (48623.11908045554, [0, -29, -13], [150, 29, 20], [78.93102684048934, 0, -2.384029267092962], 51, 19, None, None),
    "sled-switch-10": (48731.119080455544, [0, -29, -13], [150, 29, 20], [78.99909752507466, 0, -2.382070043445985], 47, 19, None, None),
    "carrier-wirehole-20": (42410.663698, [0, -18.27457249841977, -18.27457249841977],
                            [280, 18.27457249841977, 18.27457249841977], [140.2685161996549, 0, 0], 15, 9, None, None),
}
# Made after the trial, with the same tool from its saved designs: the numbers are what the tool printed.
LATER = ("sled-walls-24", "sled-third-slot", "sled-switch-10", "carrier-wirehole-20")


def tidy(x):
    """Round to 1e-6 (mm or mm3): below that the digits are integration noise."""
    if isinstance(x, float):
        return round(x, 6) + 0.0
    if isinstance(x, dict):
        return {k: tidy(v) for k, v in x.items()}
    return [tidy(v) for v in x] if isinstance(x, list) else x


def entry(name, folder, images, mass_kg, mass_basis, source=None):
    base, out = os.path.join(GOLD, folder, name), {}
    step = j.measure_step(base + ".step")
    out["step"] = {"file": folder + name + ".step", "measured_with": OCC_STEP, "size_mm": j.size_of(step), **step}
    for key, ext, read in (("stl", ".stl", j.read_stl), ("threemf", ".3mf", j.read_3mf)):
        path = next(filter(os.path.exists, (base + ext, os.path.join(MESHES.name, folder, name + ext))), None)
        if path:
            m = j.measure_mesh(read(path))
            out[key] = {"file": folder + name + ext, "measured_with": OWN_MESH, "size_mm": j.size_of(m), **m}
    out["images"] = [folder + i for i in images]
    out["expected_mass_kg"] = {"value": mass_kg(step), "basis": mass_basis}
    if source:
        out["source"] = source

    vol, lo, hi, com, faces, cyl, occ, slicer = TRIAL[name]
    log = {"solidcraft_volume_mm3": vol, "bbox_min_mm": lo, "bbox_max_mm": hi,
           "file": "printed by solidcraft-cli run while it wrote these files" if name in LATER else LOG + "log.md"}
    for k, v in (("centre_of_mass_mm", com), ("faces", faces), ("cylinder_faces", cyl),
                 ("occ_judge_txt_volume_mm3", occ), ("judge_txt_slicer_stl_volume_mm3", slicer)):
        if v is not None:
            log[k] = v
    out["trial_log"] = log
    diff = []

    def differs(what, here, there, right):
        diff.append({"number": what, "from_files": here, "from_trial": there, "right": right})
    if occ and abs(occ - step["volume_mm3"]) > 1e-3:
        differs("STEP volume, occ_judge.txt, mm3", step["volume_mm3"], occ,
                "from_files. The trial's script used OpenCascade's fixed-order integration, which reads the "
                "carrier low. Working the carrier out by hand gives 42410.663698, as SolidCraft reports.")
    if slicer and name == "led" and abs(slicer - out["stl"]["volume_mm3"]) > 1e-3:
        differs("STL volume, judge.txt (slicer), mm3", out["stl"]["volume_mm3"], slicer,
                "from_files. The slicer adds up in single precision; the trial's own verify.py, rerun on the same "
                "file, agrees with from_files.")
    if faces and faces != step["face_count"]:
        differs("face count", step["face_count"], faces,
                "both. SolidCraft counts touching faces on one cylinder once; the STEP file writes each rail and each "
                "rounded wall top as two half faces. cylindrical_surfaces uses SolidCraft's way of counting.")
    if abs(vol - step["volume_mm3"]) > 1e-6 * vol:
        differs("STEP volume, log.md, mm3", step["volume_mm3"], vol, "from_files")
    for what, a, b in (("box min", lo, step["bbox_min_mm"]), ("box max", hi, step["bbox_max_mm"]),
                       ("centre of mass", com, step["centre_of_mass_mm"])):
        if a and max(abs(p - q) for p, q in zip(a, b)) > 1e-4:
            differs(what, b, a, "from_files")
    out["differences_from_trial"] = diff
    return tidy(out)


def solid(rho):
    return lambda m: m["volume_mm3"] * 1e-9 * rho


def by_length(m):
    return j.size_of(m)[0] * 1e-3 * STRIP


def assembly(m):
    tube, carrier, *strips = sorted((b["volume_mm3"] for b in m["bodies"]), reverse=True)
    return tube * 1e-9 * PC + carrier * 1e-9 * PETG + 4 * 0.2656 * STRIP


def main():
    list(coarsen_meshes.make_all(MESHES.name))
    petg, strip = "volume x 1270 kg/m3 (PETG, printed solid)", "length x 0.03 kg per metre, not the volume"
    asm = "clear tube x 1200 kg/m3 + carrier x 1270 kg/m3 + 4 strips x 0.2656 m x 0.03 kg/m"
    again = "re-exported with solidcraft-cli 0.77.0 from the trial's saved design "
    metrics = {
        "about": "Gold numbers for the lit rocket. Millimetres and mm3 in each file's own axes. Made by make_metrics.py.",
        "made_by": "SolidCraft 0.77.0 CLI, commit 9f5429a56d39794717010ffa9141cbd9dfb0bf26",
        "stl_made_by": "coarsen_meshes.py from the STEP files, except led.stl, which is SolidCraft's own",
        "parts": {
            "sled": entry("sled", "", ["sled-top.png", "sled-below.png"], solid(PETG), petg),
            "led": entry("led", "", ["led.png"], by_length, strip),
            "light-strip": entry("light-strip", "", ["light-strip.png"], by_length, strip),
            "carrier": entry("carrier", "", ["carrier.png"], solid(PETG), petg),
            "light-assembly": entry("light-assembly", "", ["light-assembly.png", "light-assembly-section.png"], assembly, asm),
        },
        "variants": {
            "sled-L170": entry("sled-L170", "variants/", [], solid(PETG), petg, again + "a_sled_L170.sc"),
            "light-strip-n12": entry("light-strip-n12", "variants/", [], by_length, strip,
                                     again + "b_light_strip_n12.sc"),
            "light-assembly-tube320": entry("light-assembly-tube320", "variants/", [], assembly, asm,
                                            again + "d_light_assembly.sc with --param 'Lt=320 mm'"),
            "sled-walls-24": entry("sled-walls-24", "variants/", [], solid(PETG), petg,
                                   again + "a_sled.sc with --param 'wall_h=24 mm'"),
            "sled-third-slot": entry("sled-third-slot", "variants/", [], solid(PETG), petg,
                                     again + "a_sled.sc after running variants/sled-third-slot.script.json on it"),
            "sled-switch-10": entry("sled-switch-10", "variants/", [], solid(PETG), petg,
                                    again + "a_sled.sc with --param 'sw_x=10 mm'"),
            "carrier-wirehole-20": entry("carrier-wirehole-20", "variants/", [], solid(PETG), petg,
                                         again + "c_carrier.sc with --param 'wire_x=20 mm'"),
        },
    }
    with open(j.METRICS, "w") as fh:
        json.dump(metrics, fh, indent=1)
        fh.write("\n")
    for k, v in {**metrics["parts"], **metrics["variants"]}.items():
        print("%-24s %14.4f mm3  %.6f kg  %d difference(s) from the trial"
              % (k, v["step"]["volume_mm3"], v["expected_mass_kg"]["value"], len(v["differences_from_trial"])))


if __name__ == "__main__":
    sys.exit(main())
