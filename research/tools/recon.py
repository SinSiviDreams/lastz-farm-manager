"""One UI step on an LDPlayer VM, then a screenshot. Navigation only.
usage: recon.py NAME [tap X Y | back | swipe X1 Y1 X2 Y2 MS]..."""
import subprocess, sys, time
from pathlib import Path
ADB = r"C:\LDPlayer\LDPlayer14\adb.exe"
OUT = Path(__file__).resolve().parent.parent / "screens"
def adb(*a): return subprocess.run([ADB, "-s", SERIAL, *a], capture_output=True, timeout=30).stdout
lines = subprocess.run([ADB, "devices"], capture_output=True, text=True).stdout.splitlines()[1:]
SERIAL = [l.split()[0] for l in lines if l.strip().endswith("device")][0]
name, args = sys.argv[1], sys.argv[2:]
while args:
    op = args.pop(0)
    if op == "tap": adb("shell", "input", "tap", args.pop(0), args.pop(0))
    elif op == "back": adb("shell", "input", "keyevent", "4")
    elif op == "swipe": adb("shell", "input", "swipe", *[args.pop(0) for _ in range(5)])
    else: sys.exit(f"bad op {op}")
    time.sleep(2)
p = OUT / f"{name}.png"; p.write_bytes(adb("exec-out", "screencap", "-p")); print(SERIAL, p, p.stat().st_size)
