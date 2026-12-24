"""Open screens from the city one at a time, screenshot, go back. Stops if the city is not confirmed before a tap.
usage: tour.py NAME:X,Y ...   then montage.png"""
import sys, time, tempfile
from pathlib import Path
sys.path.insert(0, r"C:\dev-lastz\lastz-beepboop")
import cv2, numpy as np
from lastz_capture.config import Config
from lastz_capture.device import Device, use_adb
from lastz_capture.navigator import Navigator
use_adb(Config(instance="Ern").adb_path)
import subprocess
serial=[l.split()[0] for l in subprocess.run([Config(instance="Ern").adb_path,"devices"],capture_output=True,text=True).stdout.splitlines()[1:] if l.strip().endswith("device")][0]
dev=Device(serial, None); nav=Navigator(dev, Path(tempfile.mkdtemp()))
out=Path(__file__).resolve().parent.parent/"screens"; shots=[]
for spec in sys.argv[1:]:
    name,path=spec.split(":")
    nav.recover_to_city()
    for xy in path.split("+"):          # + = tap again on the next screen
        dev.tap(*map(int,xy.split(","))); time.sleep(3)
    img=dev.screenshot(); cv2.imwrite(str(out/f"{name}.png"),img)
    im=img.copy(); cv2.putText(im,name,(5,955),0,.8,(0,255,255),2); shots.append(im)
nav.recover_to_city()
while len(shots)%4: shots.append(np.zeros_like(shots[0]))
cv2.imwrite(str(out/"montage.png"), np.vstack([np.hstack(shots[i:i+4]) for i in range(0,len(shots),4)]))
