"""Offline analysis of the four priority cases. Never launches an app."""
import collections
import json
import pathlib

D = pathlib.Path(__file__).parent / 'results'
Q = 'archiv lic'
LABELS = ['app-prio-base-r0', 'app-prio-global-r0', 'app-prio-base-r1', 'app-prio-global-r1']


def read(n):
    p = D / (n + '.json')
    return json.loads(p.read_text()) if p.exists() else None


def delta(a, b, k, units=1):
    x, y = a.get(k, -1), b.get(k, -1)
    return (y-x)/units if 0 <= x <= y else None


def span(r,t):
    a,b = r['start'],r['end']
    wall = delta(a,b,'wall_ns',1e6)
    cpu = delta(a,b,'cpu_ns',1e6) if a.get('tid')==b.get('tid') else None
    ident = lambda s: tuple(s.get(k) for k in ('tid','nice','nice_errno','policy'))
    return dict(phase=r.get('phase',r.get('name')),provider=r.get('provider'),gen=r.get('generation'),
                start=a['wall_ns']/1e6-t,end=b['wall_ns']/1e6-t,wall=wall,cpu=cpu,
                wall_minus_cpu=wall-cpu if cpu is not None and wall is not None and wall>=cpu else None,
                user=delta(a,b,'user_us',1000),system=delta(a,b,'sys_us',1000),
                voluntary=delta(a,b,'nv'),involuntary=delta(a,b,'ni'),a=ident(a),b=ident(b))


def inspect(label):
    raw,pr = read(label),read(label+'-priority')
    failure = read(label+'-failure')
    if not raw or not pr:
        return dict(label=label, failure=failure, app_present=bool(raw), priority_present=bool(pr))
    key, = raw['keys']
    t = key['t_ms']
    frames = [f for f in raw['frames'] if t<=f['t_ms']<key['end_ms'] and f['filter']==Q]
    cur = [f for f in frames if f['display_needle']==Q]
    first = lambda fs: fs[0]['t_ms']-t if fs else None
    phases = collections.defaultdict(list)
    for r in sorted(pr['records'], key=lambda r:r['start']['wall_ns']):
        q = bytes(r['query'][:r['query_len']]).decode()
        phases[r['phase']].append((q,span(r,t)))
    get = lambda p,query=None: [s for q,s in phases[p] if query is None or q==query]
    enqueue = get('request-enqueue',Q)
    receipt = get('request-received',Q)+get('request-received-coalesced',Q)
    fast = get('FAST-coordinator',Q)
    head = fast[0] if fast else None
    inside = lambda s,p: p['start']<=s['start']<=s['end']<=p['end']
    providers = [s for s in get('provider-FAST',Q) if head and s['gen']==head['gen'] and inside(s,head)]
    for s in providers:
        s['children'] = {p:[x for x in get(p) if inside(x,s) and x['provider']==s['provider'] and x['a'][0]==s['a'][0]] for p in ('provider-query-rank-meta','native-fetch-stream-rank','PK-metadata','cache-rank')}
    global_phases = ('global-worker-entry','global-prepare','inventory-list-job','inventory-fresh-final-job','inventory-catalog-job')
    old_demotions = ('picker-warm-after-existing-demotion','maintenance-after-existing-demotion')
    global_nice = 10 if '-global-' in label else 0
    changes = get('global-priority-change')
    expected_nice = lambda p: global_nice if p in global_phases else (10 if p in old_demotions else 0)
    identities = {p:sorted({s[k] for _,s in pairs for k in ('a','b')}) for p,pairs in phases.items() if pairs}
    mismatch = {p:bad for p,ids in identities.items() if p!='global-priority-change' and (bad:=[x for x in ids if x[1:]!=(expected_nice(p),0,0)])}
    g = get('global-worker-entry')
    change_verified = len(changes)==len(g)==1 and changes[0]['a']==(g[0]['a'][0],0,0,0) and changes[0]['b']==(g[0]['a'][0],10,0,0) if global_nice else not changes
    expected = dict(request=len(enqueue)==len(receipt)==1 and bool(head) and head['gen']==enqueue[0]['gen']==receipt[0]['gen'],
                    providers=collections.Counter(s['provider'] for s in providers)=={1:1,2:1,3:1},
                    children=bool(providers) and all(len(s['children'][k])==1 for s in providers for k in ('provider-query-rank-meta','native-fetch-stream-rank','PK-metadata')),
                    required_threads=all(len(get(p))==1 for p in ('main-start','main-end','picker-search-entry','global-worker-entry','fresh-worker-entry','fresh-provider-IO')+old_demotions),
                    all_requests_accounted_for=collections.Counter(s['gen'] for s in get('request-enqueue'))==collections.Counter(s['gen'] for s in get('request-received')+get('request-received-coalesced')),
                    inventory=len(get('global-prepare'))==3 and len(get('inventory-list-job'))==len(get('inventory-fresh-final-job'))==1 and len(get('inventory-catalog-job'))==2,
                    frames=len(get('whole-frame'))==len(get('terminal-draw'))==len(get('ui-render'))>0,
                    deep_providers=collections.Counter(s['provider'] for s in get('provider-DEEP',Q))=={1:1,2:1,3:1})
    timed = lambda s: s['start']+t<raw['measurement_end_ms'] and not any(e['begin_ms']-t<=s['end'] and e['end_ms']-t>=s['start'] for e in raw['exports'])
    busy = [span(r,t) for r in raw['boundaries'] if r['name']=='busy-envelope']
    peak = max((s for s in busy if timed(s)),key=lambda s:s['wall'],default=None)
    logs = '\n'.join(p.read_text() for p in [D/('perf-'+label+'.log.1'),D/('perf-'+label+'.log')] if p.exists())
    done = next((int(l.split()[0])-t for l in logs.splitlines() if ' picker-inventory-fresh-done ' in l),None)
    eof = first([f for f in frames if not f['initial_loading']])
    return dict(label=label,failure=failure or raw.get('failure'),exit_status=raw['exit_status'],
                priority_pid=pr['pid'],lost=pr['lost'],unpublished=pr['unpublished'],arc_lost=raw['dump_summary']['lost'],
                dump_after_measurement=bool(get('main-end') and get('main-end')[0]['start']+t>=raw['measurement_end_ms']),
                schedstat=pr['schedstat_availability_once_main_start'],counts={p:len(rows) for p,rows in phases.items()},
                expected_phases=expected,identities=identities,priority_mismatch=mismatch,global_change_verified=change_verified,
                enqueue=enqueue,receipt=receipt,fast=fast,initial_providers=providers,
                global_work=[s for p in global_phases+('fresh-provider-IO',) for s in get(p)],
                frames=[s for p in ('whole-frame','terminal-draw','ui-render') for s in get(p) if timed(s)],
                echo_ms=first(frames),first_meaningful_ms=first([f for f in cur if f['label_top_ids'] or f['history_top_ids']]),
                first_history_ms=first([f for f in cur if f['history_top_ids']]),final_ms=first([f for f in cur if f['complete']]),
                fresh_done_ms=done,eof_ms=eof,eof_after_fresh=bool(eof is not None and done is not None and eof>=done),
                ui_max=peak,geometry=collections.Counter(s['rows'] for s in raw['screens']),
                false_empty=sum('No matching' in s['text'] for s in raw['screens']),exports=[e['data'] for e in raw['exports']])


runs = [inspect(label) for label in LABELS]
order = read('app-prio-run-order') or []
frozen = read('app-prio-frozen-receipt') or {}
prior = read('app-arcpure-frozen-receipt') or {}
exports = [e for r in runs for e in r.get('exports',[]) if e and e.get('map')]
parity = len(exports)==4 and len({(e['map']['query'],e['map']['count'],e['map']['signature'],e['choice_count'],e['choice_order_sha256']) for e in exports})==1
out = dict(runs=runs,execution_order_matches=[x['label'] for x in order]==LABELS,
           freeze_unchanged=frozen.get('unchanged') is True and len(frozen['before'])==7,
           same_frozen_receipt_as_short8=bool(frozen and frozen.get('before')==prior.get('after')),
           map_and_order_parity=parity, warm_final_p95_measured=False)
(D/'app-prio-analysis.json').write_text(json.dumps(out,indent=2)+'\n')
for r in runs:
    print(r['label'], {k:r.get(k) for k in ('failure','first_history_ms','final_ms','expected_phases','priority_mismatch','global_change_verified')})
print({k:v for k,v in out.items() if k!='runs'})
