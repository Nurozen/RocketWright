#!/usr/bin/env python3
"""What a running process has cost the processor so far: cpu_work.py <pid>, one JSON object.

`cpu_ms` is the time all its threads have run, user and system, which does not count the time it
waits for its turn on a busy machine. It still depends on the load: a busy machine is clocked lower and
hands out its slow cores. `instructions` hardly does, and is null where the system does not count them
for others to read (it does on macOS). `peak_bytes` is the most memory it has had. For cad-pins.ts,
cad-sync-gate.ts and scripts/cad/bench.py; `ps` rounds to a second on Linux.
"""
import ctypes
import json
import os
import struct
import sys


def on_macos(pid):
    # proc_pid_rusage(RUSAGE_INFO_V4), <sys/resource.h>: a uuid, then 64-bit numbers.
    info = ctypes.create_string_buffer(512)
    if ctypes.CDLL("/usr/lib/libproc.dylib").proc_pid_rusage(pid, 4, info):
        sys.exit("cpu_work: no process %d to look at" % pid)
    numbers = struct.unpack_from("<35Q", info, 16)
    base = (ctypes.c_uint32 * 2)()
    ctypes.CDLL("/usr/lib/libSystem.dylib").mach_timebase_info(base)
    return (numbers[0] + numbers[1]) * base[0] / base[1] / 1e6, numbers[29], numbers[28]


def on_linux(pid):
    # After the name, which may have spaces and brackets of its own: utime and stime.
    with open("/proc/%d/stat" % pid, encoding="utf8") as f:
        fields = f.read().rpartition(")")[2].split()
    with open("/proc/%d/status" % pid, encoding="utf8") as f:
        peak = next(int(l.split()[1]) * 1024 for l in f if l.startswith("VmHWM:"))
    return (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK"), None, peak


def children(pid):
    """The processes that `pid` started and that still run, by number and name."""
    if sys.platform == "darwin":
        lib, found = ctypes.CDLL("/usr/lib/libproc.dylib"), (ctypes.c_int * 1024)()
        ids = found[:max(0, lib.proc_listchildpids(pid, found, ctypes.sizeof(found)))]
        name = ctypes.create_string_buffer(256)
        return [(i, name.value.decode(errors="replace")) for i in ids if lib.proc_name(i, name, 256) > 0]
    rows = []
    for task in os.listdir("/proc/%d/task" % pid):
        with open("/proc/%d/task/%s/children" % (pid, task), encoding="utf8") as f:
            for i in map(int, f.read().split()):
                with open("/proc/%d/comm" % i, encoding="utf8") as c:
                    rows.append((i, c.read().strip()))
    return rows


def work(pid):
    cpu_ms, instructions, peak = (on_macos if sys.platform == "darwin" else on_linux)(pid)
    return {"cpu_ms": round(cpu_ms, 1), "instructions": instructions, "peak_bytes": peak}


if __name__ == "__main__":
    print(json.dumps(work(int(sys.argv[1]))))
