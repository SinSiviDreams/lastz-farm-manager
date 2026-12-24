import subprocess,time,sys
A,D=sys.argv[1:3]
for label,cmd in (("raw",["exec-out","screencap"]),("png",["exec-out","screencap","-p"])):
    t=[]
    for _ in range(8):
        s=time.time(); n=len(subprocess.run([A,"-s",D,*cmd],capture_output=True).stdout); t.append(time.time()-s)
    print(label,n,"bytes  median %.0f ms  max %.0f ms"%(sorted(t)[4]*1000,max(t)*1000))
p=subprocess.Popen([A,"-s",D,"exec-out","su -c 'tcpdump -i any -U -s 0 -w - tcp portrange 8100-8400 2>/dev/null'"],stdout=subprocess.PIPE)
import threading
got=[]
def rd():
    while True:
        b=p.stdout.read1(65536)
        if not b: break
        got.append((time.time(),len(b)))
threading.Thread(target=rd,daemon=True).start()
s=time.time(); time.sleep(20); p.kill()
print("live stream: chunks",len(got),"bytes",sum(n for _,n in got),"arrivals(s)",[round(t-s,1) for t,_ in got][:15])
