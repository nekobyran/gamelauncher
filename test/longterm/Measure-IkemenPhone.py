"""Collect a fresh, foreground-only Android match trace. Stop before any input on focus loss."""
import argparse
import datetime as dt
from io import BytesIO
from pathlib import Path
import re
import statistics
import subprocess
import time
from PIL import Image

parser = argparse.ArgumentParser()
parser.add_argument('serial')
parser.add_argument('target', choices=['wine', 'go01', 'vore'])
parser.add_argument('label')
parser.add_argument('operations', nargs='*')
parser.add_argument('--adb', default='D:/vibecoding/sdk/android/platform-tools/adb.exe')
args = parser.parse_args()
pkg = 'app.gamelauncher.touhu.' + args.target
component = 'org.libsdl.app.SDLActivity' if args.target == 'go01' else 'app.gamenative.MainActivityAliasDefault'
root = Path(__file__).resolve().parents[2] / 'test/longterm'
stamp = dt.datetime.now().strftime('%Y%m%d-%H%M%S-%f')
out = root / f'perf-{args.label}-{stamp}'
out.mkdir(parents=True)
print(out, flush=True)

def adb(*cmd):
    return subprocess.check_output([args.adb, '-s', args.serial, *cmd], timeout=22)

def shell(cmd):
    return adb('shell', cmd).decode('utf-8', errors='replace').strip()

def foreground():
    result = shell('dumpsys activity activities | grep -E "^Display #|mResumedActivity" | '
                   "sed -n '/^Display #0 /,$p' | sed -n '1,2p'; "
                   "dumpsys window displays | sed -n '/Display: mDisplayId=0 /,$p' | "
                   "grep mCurrentFocus | sed -n '1p'")
    if 'Display #0' not in result or not re.search(r'mResumedActivity: .* u0 '+re.escape(pkg)+'/', result):
        raise SystemExit('Stopped, game is not resumed on display 0')
    if 'mCurrentFocus=Window' not in result or 'u0 '+pkg+'/' not in result.split('mCurrentFocus=')[-1]:
        raise SystemExit('Stopped, another window has focus')

start = time.perf_counter()

def mark(name, detail=''):
    line = f'{time.perf_counter()-start:.3f} {name} {detail}'
    print(line, flush=True)
    with (out/'steps.txt').open('a', encoding='utf8') as f:
        print(line, file=f)

def screen(name, save=True):
    foreground()
    pic = adb('exec-out', 'screencap', '-p')
    foreground()
    im = Image.open(BytesIO(pic))
    if save:
        (out/f'{name}.png').write_bytes(pic)
        mark(name, f'{im.width}x{im.height}')
    return pic, im

def telemetry(name, display=False):
    foreground()
    if display or args.target == 'go01':
        layers = shell('dumpsys SurfaceFlinger --list').splitlines()
        candidates = [s for s in layers if 'SurfaceView' in s and pkg in s]
        for layer in candidates:
            raw = adb('shell', 'dumpsys SurfaceFlinger --latency ' + repr(layer)).decode('utf-8')
            stamps = [int(x.split()[1]) for x in raw.splitlines() if len(x.split()) == 3
                      and 0 < int(x.split()[1]) < 2**63 - 1]
            if len(stamps) < 3:
                continue
            spans = [(b-a)/1e6 for a,b in zip(stamps, stamps[1:]) if b > a]
            if not spans:
                continue
            foreground()
            (out / f'{name}.tsv').write_text(raw, encoding='utf-8')
            mark(name, f'frames={len(stamps)} present_fps={1000/statistics.mean(spans):.2f} '
                       f'p95_ms={sorted(spans)[(95*len(spans)-1)//100]:.3f}')
            return
        raise SystemExit('No populated SurfaceView layer')
    pid = shell('pidof '+pkg).split()[0]
    data = shell(f'logcat -d --pid={pid} -s LauncherOwnedRuntime:I | grep "stage=renderer_telemetry" | tail -90')
    if data:
        (out/f'{name}.log').write_text(data+'\n', encoding='utf8')
        row = data.splitlines()[-1]
        mark(name, ' '.join(re.findall(r'\b(?:producer_latest_serial|game_submit_samples|game_submit_fps|fresh_output_p95_ms|interpolated_frame_samples)=\S+',row)))
    else:
        mark(name, 'no Wine renderer samples')

def gesture(op):
    foreground()
    raw = [int(x) for x in op.split(',')]
    if len(raw) == 3:
        raw = raw[:2] + raw
    x,y,X,Y,ms = raw
    shell('input -d 0 swipe %d %d %d %d %d' % (x,y,X,Y,ms))
    mark('input', op)

def settle():
    # A full rolling window must belong to this screen, even at 7 FPS.
    foreground()
    pid = shell('pidof '+pkg).split()[0]
    deadline = time.monotonic()+120
    first = None
    while time.monotonic() < deadline:
        row = shell(f'logcat -d --pid={pid} -s LauncherOwnedRuntime:I | grep "stage=renderer_telemetry" | tail -1')
        match = re.search(r'\bproducer_latest_serial=(\d+)', row)
        if match:
            current = int(match[1])
            if first is None:
                first = current
            if current-first >= 512:
                mark('settled', f'new_submissions={current-first}')
                return
        time.sleep(2)
        foreground()
    raise SystemExit("No complete rolling window on the current screen")

def capture_menu(timeout):
    while time.perf_counter()-start < timeout:
        pic, im = screen('',False)
        # Menu art occupies the middle. Neither black transitions nor the loader count.
        pixels = [im.getpixel((im.width*i//30, im.height*j//18))[:3]
                  for i in range(5,25) for j in range(2,16)]
        if sum(1 for r,g,b in pixels if r>125 and g>78 and b>68)>134 and len(set(pixels))>32:
            (out/'menu.png').write_bytes(pic)
            mark('menu-candidate')
            return
        time.sleep(1.45)
    raise SystemExit('Menu timeout')

for op in args.operations:
    if op == 'cold':
        shell('am force-stop '+pkg)
        start = time.perf_counter()
        mark('start', shell('am start --display 0 -W -n '+pkg+'/'+component).replace('\n',' '))
    elif op in ('menu', 'first-menu'):
        # Upgrades also install the asset payload. Never count installation
        # time as a normal cold process launch.
        capture_menu(360 if op == 'first-menu' else 135)
    elif op == 'settle':
        settle()
    elif op == 'back':
        foreground()
        shell('input -d 0 keyevent 4')
    elif op.startswith('shot-'):
        screen(op[5:])
    elif op.startswith('fps-'):
        telemetry(op[4:])
    elif op.startswith('display-'):
        telemetry(op, display=True)
    elif op == 'resume':
        foreground()
        original = shell('pidof ' + pkg).split()[0]
        shell('input -d 0 keyevent KEYCODE_HOME')
        time.sleep(3)
        mark('resume', shell('am start --display 0 -W -a android.intent.action.MAIN '
                             '-c android.intent.category.LAUNCHER -n ' + pkg + '/' + component)
             .replace('\n', ' '))
        foreground()
        if shell('pidof ' + pkg).split()[0] != original:
            raise SystemExit('Process was replaced instead of resuming')
        mark('process-retained')
    elif op.startswith('wait-'):
        time.sleep(float(op[5:]))
    elif op=='layers':
        foreground()
        mark('layers', shell("dumpsys SurfaceFlinger --list | grep -F '"+pkg+"' | grep -i 'SurfaceView'"))
    elif op=='mem':
        foreground()
        info = shell('dumpsys meminfo ' + pkg)
        rows = [line.strip() for line in info.splitlines()
                if re.search('TOTAL PSS:|TOTAL RSS:|Graphics:|Native Heap:', line, re.I)]
        if rows:
            mark('mem', ' '.join(rows))
        else:
            # Some Android releases only print the uptime when meminfo is busy.
            foreground()
            rss = shell('ps -A -o RSS,NAME | grep -F " ' + pkg + '"')
            mark('rss-kib-only', rss)
    else:
        gesture(op)
