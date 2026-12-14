"""Windows only. Run separately from the app under test. Requires psutil."""
import ctypes as c, re, statistics as st, sys, psutil, time, json, pathlib
from collections import defaultdict
pdh=c.WinDLL('pdh')
ref=c.byref
class Value(c.Structure):
    _fields_=[('status',c.c_uint32),('value',c.c_double)]
class Item(c.Structure):
    _fields_=[('name',c.c_wchar_p),('data',Value)]
q=c.c_void_p()
assert not pdh.PdhOpenQueryW(None,0,ref(q))
counters={}
for key,path in dict(engine=r'\GPU Engine(*)\Utilization Percentage',vram=r'\GPU Process Memory(*)\Dedicated Usage',shared=r'\GPU Process Memory(*)\Shared Usage').items():
    h=c.c_void_p()
    if not pdh.PdhAddEnglishCounterW(q,path,0,ref(h)): counters[key]=h
def gpu(pids):
    data=defaultdict(float)
    pdh.PdhCollectQueryData(q)
    for key,h in counters.items():
        size,n=c.c_uint32(),c.c_uint32()
        f=pdh.PdhGetFormattedCounterArrayW
        f(h,0x200,ref(size),ref(n),None)
        if not size.value: continue
        buf=c.create_string_buffer(size.value+16384)
        size.value=len(buf)
        if f(h,0x200,ref(size),ref(n),buf): continue
        items=c.cast(buf,c.POINTER(Item))
        for i in range(n.value):
            name=items[i].name or ''
            m=re.search('pid_([0-9]+)_',name)
            if not m or int(m[1]) not in pids or items[i].data.status>1: continue
            if key=='engine':
                data[name.split('engtype_')[-1].split('#')[0]]+=items[i].data.value
            else: data[key]+=items[i].data.value/2**20
    return data

def measure(root,seconds,delay=.5):
    parent=psutil.Process(root)
    prev,rows,proc={},[],defaultdict(float)
    start=last=time.perf_counter()
    while True:
        now=time.perf_counter()
        dt=now-last
        row=defaultdict(float)
        active=set()
        for p in [parent]+parent.children(recursive=True):
            try:
                with p.oneshot():
                    name=p.name()
                    m=p.memory_info()
                    t=p.cpu_times()
                    io=p.io_counters()
                    key=p.pid,p.create_time()
                    val=t.user+t.system,io.read_bytes/2**20,io.write_bytes/2**20
                    row['threads']+=p.num_threads()
                    row['handles']+=p.num_handles()
            except psutil.Error:continue
            active.add(p.pid)
            row['rss']+=m.rss/2**20
            row['private']+=m.private/2**20
            row['n']+=1
            proc[name]=max(proc[name],m.rss/2**20)
            old=prev.get(key,val)
            row['cpu']+=100*(val[0]-old[0])/dt/psutil.cpu_count()
            row['read']+=(val[1]-old[1])/dt
            row['write']+=(val[2]-old[2])/dt
            prev[key]=val
        row.update(gpu(active))
        if last!=start:rows.append(dict(row))
        last=now
        if now-start>=seconds:break
        time.sleep(max(.01,delay-(time.perf_counter()-now)))
    keys=set().union(*rows)
    return dict(seconds=round(last-start,2),samples=len(rows),processes=list(proc),mean={k:round(st.mean(r.get(k,0) for r in rows),3) for k in keys},peak={k:round(max(r.get(k,0) for r in rows),3) for k in keys},raw=rows)
if __name__=='__main__':
    result=measure(int(sys.argv[1]),float(sys.argv[2]))
    pathlib.Path(sys.argv[3]).write_text(json.dumps(result))
    print(result['processes'],result['mean'],result['peak'])
