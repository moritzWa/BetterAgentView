#!/usr/bin/env python3
"""Next HEAD only. Uses real PTY input and structured draw/action receipts, NEVER real restore/open.
Run after porting the bench pre-dispatch fence to the new HEAD. No Space creation/build/migration here.
Fails closed if no structured frame/fence receipt. Cases: navigate during landing answers, Enter after navigation,
change query and immediately Enter (must reject, or explicitly stay pending, never open an old-query ID).
"""
import argparse,json,os,time
from types import SimpleNamespace
import bench
from measure_next import frames

def action_rows(path):
    out=[]
    for l in open(path,errors="replace"):
        if " bench-action " in l:
            r=json.loads(l.split(" bench-action ",1)[1]); r["state"]=json.loads(r["state"]); out.append(r)
    return out

def run(binary,label="next-navigation"):
    args=SimpleNamespace(binary=binary,label=label,cols=160,rows=50,tmux=False)
    term,perf,_,_=bench.launch(args)
    checks=[]
    def frame():
        fs=frames(perf)
        if not fs: raise AssertionError("no structured frame: hooks missing")
        return fs[-1]
    def enter_check(intended,stale=False):
        before=len(action_rows(perf)); term.send("Enter"); time.sleep(.25)
        new=action_rows(perf)[before:]
        if stale:
            assert not new, "STALE QUERY accepted an action: "+repr(new)
        else:
            assert len(new)==1 and new[0].get("fenced") is True, "missing/duplicate fenced action"
            assert new[0]["target"]==intended, "Enter opened a different selected ID"
            assert new[0]["state"]["answered"]==new[0]["state"]["filter"].lower(), "stale selection accepted"
        checks.append(dict(intended=intended,stale=stale,receipts=new))
    try:
        bench.wait_for(term,"describe a task",120); term.send("C-g"); bench.wait_for(term,"find session",30)
        term.send("arch",literal=True)
        deadline=time.monotonic()+5
        while time.monotonic()<deadline:
            f=frame()
            if f.get("answered")=="arch" and f.get("top"): break
            time.sleep(.001)
        before_nav=frame()
        term.send("Down"); time.sleep(.006)
        term.send("Up"); time.sleep(.006)
        term.send("Down"); time.sleep(.006); intended=frame()["selected"]
        checks.append(dict(before_navigation=before_nav,after_navigation=frame()))
        assert intended, "no selected row after Down"
        time.sleep(.35)
        assert frame()["selected"]==intended, "async answer changed intended ID after navigation"
        enter_check(intended)
        # Some app versions close the picker even with the action fenced. Reopen safely.
        term.send("Escape"); time.sleep(.08); term.send("C-g"); time.sleep(.1)
        term.send("lead",literal=True); time.sleep(.5)
        term.send("Down"); time.sleep(.03); intended=frame()["selected"]
        term.send("BSpace"); term.send("zzq",literal=True) # backspace + new sparse query while old rows are visible
        enter_check(intended,stale=True)
        checks.append(dict(refusal_screen=term.screen()))
    finally: term.close()
    return checks
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",required=True);p.add_argument("--label",default="next-navigation");a=p.parse_args()
    print(json.dumps(run(a.binary,a.label),indent=2))
