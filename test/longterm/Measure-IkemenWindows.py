"""Run Ikemen's own Quick VS in a disposable staging directory. No desktop input."""
from pathlib import Path
import argparse
import ctypes
import datetime as dt
import subprocess
import time
import shutil
import os
import runpy

parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("label")
parser.add_argument("--exe", type=Path)
parser.add_argument("--config", type=Path)
args = parser.parse_args()
root = args.directory.resolve()
evidence = Path(__file__).resolve().parents[2] / "test/longterm" / (
    "perf-" + args.label + "-" + dt.datetime.now().strftime("%Y%m%d-%H%M%S-%f"))
evidence.mkdir()
print(evidence, flush=True)
comparison = Path(__file__).resolve().parents[1] / "shortterm/ikemen-compare"
if not (root.is_relative_to(Path("H:/vibecoding/gamelauchertarget/ikemen-r22").resolve())
        or root.parent == comparison):
    raise ValueError("The probe needs a private test stage")
if args.exe:
    shutil.copyfile(args.exe, root / "Ikemen_GO.exe")
    subprocess.run([args.exe.with_name('sff-index.exe'), root / 'chars'], check=True)
initial_ini = (root / 'save/config.ini').read_bytes()
if args.config:
    # Reset only the disposable copy. A crashed run can leave rewritten
    # defaults and obsolete options in that copy.
    target_ini = root / 'save/config.ini'
    shutil.copyfile(args.config, target_ini)
    build = Path(__file__).resolve().parents[2] / "command/longterm/Build-IkemenRuntimeBundle.py"
    runpy.run_path(str(build))["configure"](target_ini)
select = (root / "data/select.def").read_text(encoding="utf8")
players = [line.split(",")[0].strip() for line in select.splitlines()
           if ".def," in line and not line.strip().startswith(";")]
trace = root / 'save' / (evidence.name + '.csv')
match = root / 'save' / (evidence.name + '.txt')
probe = root / "external/mods/zz_performance.lua"
probe.write_text(r"""
local f = assert(io.open('save/@TRACE@', 'w'))
local function stamp(event)
    f:write(getTimestamp() .. ',' .. event .. ',' .. tostring(getGameFPS()) .. '\n')
    f:flush()
end
stamp('modules')
local preload = main.f_startPreloads
main.f_startPreloads = function(...)
    stamp('preloading')
    preload(...)
    stamp('preloaded')
end
local counter = 0
hook.add('loop#quickvs', 'perf', function()
    counter = counter+1
    if counter == 1 or counter%60 == 0 then stamp('frame' .. tostring(counter)) end
end)
""".replace("@TRACE@", trace.name), encoding="utf8", newline="\n")
startup = subprocess.STARTUPINFO()
startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
startup.wShowWindow = subprocess.SW_HIDE


class PerformanceInfo(ctypes.Structure):
    _fields_ = [('size', ctypes.c_uint32)] + [
        (key, ctypes.c_size_t) for key in ('commit', 'limit', 'peak', 'physical', 'free',
                                          'cache', 'kernel', 'paged', 'nonpaged', 'page_size')
    ] + [(key, ctypes.c_uint32) for key in ('handles', 'processes', 'threads')]


def memory():
    status = PerformanceInfo()
    if not ctypes.windll.psapi.GetPerformanceInfo(ctypes.byref(status), ctypes.sizeof(status)):
        raise ctypes.WinError()
    return 100 * (1 - status.free / status.physical), (status.limit - status.commit) * status.page_size


# The build gate admits the parent. Check again before launching the game,
# after indexing and other concurrent jobs may have changed commit pressure.
load, available = memory()
if load >= 80 or available < 4 * 1024**3:
    print("Waiting for memory before starting the match", flush=True)
    while load >= 80 or available < 4 * 1024**3:
        time.sleep(5)
        load, available = memory()
minimum = available
print(f"Memory load={load:.1f}% free_commit={available/1024**3:.2f} GiB", flush=True)
stamp = time.time()
started = time.monotonic()
cmd = [str(root / "Ikemen_GO.exe"), "-windowed", "-nojoy", "-setvolume", "0",
       "-loadmotif", "-p1", players[0], "-p2", players[11], "-s", "stages/silver.def",
       "-rounds", "1", "-time", "8", "-p1.ai", "4", "-p2.ai", "4", "-log", "save/" + match.name]
env = dict(os.environ, SDL_VIDEO_WINDOW_POS="-4096,-4096")
with (evidence / "stdout.log").open("wb") as stdout:
    proc = subprocess.Popen(cmd, cwd=root, env=env, startupinfo=startup,
                            stdout=stdout, stderr=subprocess.STDOUT)
    print("Started",proc.pid,flush=True)
    while proc.poll() is None:
        minimum = min(minimum, memory()[1])
        reports = [f for f in (root / "save/logs").glob("*.log") if f.stat().st_mtime > stamp]
        if reports or time.monotonic()-started > 180:
            if reports:
                for report in reports:
                    shutil.copy2(report, evidence)
                    print(report.read_text(encoding="utf-8", errors="replace")[:1000])
            proc.terminate()
            proc.wait(timeout=10)
            break
        time.sleep(0.4)
elapsed = time.monotonic()-started
times = (ctypes.c_uint64 * 4)()
handle = ctypes.c_void_p(int(proc._handle))
if not ctypes.windll.kernel32.GetProcessTimes(handle,
        *(ctypes.byref(times, 8*i) for i in range(4))):
    raise ctypes.WinError()
io_counts = (ctypes.c_uint64 * 6)()
if not ctypes.windll.kernel32.GetProcessIoCounters(handle, ctypes.byref(io_counts)):
    raise ctypes.WinError()
summary = (f'elapsed={elapsed:.3f} cpu={(times[2]+times[3])/1e7:.3f} '
           f'exit={proc.returncode} min_commit_gib={minimum/1024**3:.3f} '
           f'read_operations={io_counts[0]} read_bytes={io_counts[3]}')
if trace.exists() and trace.stat().st_mtime > stamp:
    for row in trace.read_text(encoding="utf8").splitlines():
        wall, event, _ = row.split(",", 2)
        if event == "frame1":
            summary += f' first_frame_s={dt.datetime.fromisoformat(wall).timestamp()-stamp:.3f}'
            break
print(summary,flush=True)
(evidence / 'elapsed.txt').write_text(summary,encoding='utf8')
if trace.exists() and trace.stat().st_mtime > stamp:
    shutil.copyfile(trace, evidence / 'performance.csv')
    print(trace.read_text(encoding="utf-8")[:850])
if proc.returncode or not match.exists() or match.stat().st_mtime < stamp:
    raise SystemExit("No completed match. See " + str(evidence))
shutil.copyfile(match, evidence / 'quick-match.txt')
print("Quick VS completed")
(root / 'save/config.ini').write_bytes(initial_ini)
