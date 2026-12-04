#!/usr/bin/env python3
"""Strict next-iteration analysis. Never treat echo, stale rows, or an empty partial as search latency.
Frames: structured JSON suffix of picker-draw. Ground truth: per-query completed top IDs from a separate settled
calibration with the SAME binary/data, not a fast partial. Every key is bounded by the next key so a later visit to
that query cannot rescue a missed answer. Empty final results require an explicit complete frame.
"""
import json

def ascii_lower(text):
    return text.translate(str.maketrans("ABCDEFGHIJKLMNOPQRSTUVWXYZ","abcdefghijklmnopqrstuvwxyz"))

def frames(path):
    out=[]
    import os
    for part in (path+'.1',path):
        if not os.path.exists(part): continue
        for line in open(part, errors="replace"):
            if " picker-draw " not in line or " {" not in line: continue
            state=json.loads(line[line.index(" {")+1:]); state["t_ms"]=int(line.split()[0]); out.append(state)
    return out

def measure(keys, draws, truth):
    result=[]
    for i,key in enumerate(keys):
        q=ascii_lower(key["state"]); start=int(key["t_ms"]) # app perf timestamps have 1 ms precision
        end=int(key.get("end_ms", keys[i+1]["t_ms"] if i+1<len(keys) else start+30000))
        relevant=[f for f in draws if start<=f["t_ms"]<end and ascii_lower(f["filter"])==q]
        current=[f for f in relevant if f.get("answered")==q or len(q.strip())<3]
        gt=truth[q] # Missing ground truth is a hard error, never assume empty.
        good=[f for f in current if (bool(f["top"]) if gt else f.get("complete") is True)]
        final=[f for f in current if f.get("complete") is True and f["top"]==gt]
        def latency(fs): return fs[0]["t_ms"]-start if fs else None
        changes=reorders=replacements=selected_replacements=0
        for a,b in zip(relevant,relevant[1:]):
            if a["top"]!=b["top"]:
                changes+=1
                if sorted(a["top"])==sorted(b["top"]): reorders+=1
                else: replacements+=1
                if a.get("selected")!=b.get("selected"): selected_replacements+=1
        result.append(dict(state=q,echo_ms=latency(relevant),meaningful_ms=latency(good),
            final_ms=latency(final),skipped=not bool(good),changes=changes,reorders=reorders,
            replacements=replacements,selected_replacements=selected_replacements))
    return result

def completed_truth(draws):
    truth={}
    for f in draws:
        q=ascii_lower(f["filter"])
        if f.get("complete") is True and (f.get("answered")==q or len(q.strip())<3):
            truth[q]=f["top"]
    return truth

if __name__=="__main__":
    import argparse
    p=argparse.ArgumentParser()
    p.add_argument("run_json"); p.add_argument("perf_log"); p.add_argument("truth_log")
    a=p.parse_args(); run=json.load(open(a.run_json)); truth=completed_truth(frames(a.truth_log))
    output={}
    for kind in ("isolated","slow","first_keys","iso_all","slow_all"):
        keys=sorted(run.get(kind,[]),key=lambda k:k["t_ms"])
        if keys: output[kind]=measure(keys,frames(a.perf_log),truth)
    print(json.dumps(output,indent=2))
