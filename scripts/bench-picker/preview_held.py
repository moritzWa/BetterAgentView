"""Untimed held proof. Exact-ID selection uses normal keyboard navigation."""
import os
import pathlib
import time


def configure(label, identity, query):
    key = 'AGENTVIEW_BENCH_PROVIDER_PREVIEW_GATE'
    os.environ.pop(key, None)
    if (identity['arm'],identity['mode'],query)!=('candidate','held','archiv lic'):
        return None
    p = pathlib.Path('/home/cua/bench/results')/(label+'-provider.gate')
    assert not any(p.with_suffix(ext).exists() for ext in ('.entered','.release','.left'))
    os.environ[key]=str(p)
    return p


def prove(r, p, q, gates, navigate):
    if p is None:
        return None
    entered, release, left = (p.with_suffix(ext) for ext in ('.entered','.release','.left'))
    now = lambda: time.time_ns()/1e6
    start = now()
    result = {}
    try:
        def rendered(f):
            return entered.exists() and f['filter']==q and f['display_needle']==q and f['current'] and f['held_preview_present'] and f['initial_loading'] and not f['search_complete']
        first = r.wait(rendered,1.5)
        id_ = entered.read_text()
        target = r.command(5)
        assert id_ and target['id']==id_ and target['position'] is not None
        exact = navigate(r,target['position'],id_,.5)
        assert rendered(exact) and exact['selected']==id_
        r.command(2)
        before=r.u64(32)
        screen=r.term.screen()
        r.term.send('Enter')
        r.idle(.04)
        after=r.u64(32)
        r.command(2)
        end=now()
        frames=[f for f in r.fs if first['t_ms']<=f['t_ms']<=end and f['filter']==q]
        result.update(id=id_,first=first,exact=exact,screen=screen,action_count=[before,after],
                      held=entered.exists() and not left.exists() and not release.exists(),
                      inventory_held=gates.global_path.with_suffix('.entered').exists() and not gates.global_path.with_suffix('.release').exists(),
                      frames_checked=len(frames),monotonic=bool(frames) and all(rendered(f) for f in frames),end_ms=end)
    except Exception as exc:
        result['failure']=repr(exc)
    finally:
        result['release_ms']=now()
        release.write_text('release after candidate preview proof')
        r.diag.append(dict(kind='held-provider-preview-proof',begin_ms=start,end_ms=result['release_ms']))
    return result
