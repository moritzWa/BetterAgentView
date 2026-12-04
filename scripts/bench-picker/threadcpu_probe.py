import ctypes,os,json,pathlib,shutil
L=ctypes.CDLL(None,use_errno=True)
class TS(ctypes.Structure):_fields_=[('s',ctypes.c_long),('n',ctypes.c_long)]
t=TS();vals=[];codes=[];res=TS();rc=L.clock_getres(3,ctypes.byref(res))
for _ in range(128):codes.append(L.clock_gettime(3,ctypes.byref(t)));vals.append(t.s*1000000000+t.n)
out=dict(clock='CLOCK_THREAD_CPUTIME_ID',return_codes=sorted(set(codes)),clock_getres_rc=rc,res_ns=res.s*1000000000+res.n,min_positive_delta_ns=min([b-a for a,b in zip(vals,vals[1:])if b>a],default=None),distinct=len(set(vals)),python_arch=os.uname().machine,proc_self_stat=pathlib.Path('/proc/self/stat').read_text(),schedstat=pathlib.Path('/proc/self/schedstat').read_text()if pathlib.Path('/proc/self/schedstat').exists()else'unavailable',tools={x:shutil.which(x)for x in ['perf','gdb','readelf','nm','objdump','file','rustc','cargo']})
p=pathlib.Path('/home/cua/bench/results/threadcpu-probe.json');p.write_text(json.dumps(out,indent=2));print(json.dumps(out,indent=2))
