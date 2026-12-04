"""Render/action proof and short gates, checked after the actual-app job."""
import json
import pathlib
import re
import unicodedata

D = pathlib.Path(__file__).parent/'results'
analysis=json.loads((D/'app-preview-analysis.json').read_text())
raw=json.loads((D/'app-preview-held-candidate-archiv_lic.json').read_text())
proof=raw.get('held_preview_proof') or {}
preview_id=proof.get('id')
exact=proof.get('exact') or {}
seen=[p for p in raw.get('proofs',[]) if p['current'] and p['selected']==preview_id and p['filter']==p['needle']=='archiv lic' and p['generation']==exact.get('generation') and p['t_ms']<=proof.get('end_ms',0) and p['initial_loading'] and not p['search_complete']]
checkpoints=[p for p in seen if p['kind']=='checkpoint']
actions=[p for p in seen if p['kind']=='action']
row=next((x for p in checkpoints for x in p['page'] if x['id']==preview_id),{})
def norm(s):
    return ' '.join(unicodedata.normalize('NFKC',s).casefold().split())
screen=proof.get('screen') or []
name=norm(row.get('name') or '')
snippet=norm(row.get('snippet') or '')
# The actual UI ellipsizes long titles to the title column. Match the rendered
# selected title prefix and a distinctive snippet fragment on the adjacent line.
shown=False
for i,line in enumerate(screen[:-1]):
    m=re.search(r'›\s*(.*?)\s{2,}Codex\s+·',line)
    if m and name and snippet:
        title=norm(m[1].rstrip().rstrip('…'))
        below=norm(screen[i+1])
        shown |= len(title)>=12 and name.startswith(title) and any(snippet[j:j+24] in below for j in range(max(0,len(snippet)-23)))
left=D/'app-preview-held-candidate-archiv_lic-provider.left'
log=(D/'perf-app-preview-held-candidate-archiv_lic.log').read_text().splitlines()
case_times=[f['t_ms'] for f in raw['frames'] if proof.get('first',{}).get('t_ms',float('inf'))<=f['t_ms']<=proof.get('end_ms',0) and f['filter']=='archiv lic']
fast_end=lambda kind: next((int(l.split()[0]) for l in log if kind in l and '"archiv lic" fast in' in l),None)
other=fast_end('history-search-v2-49ae3dbe0efe6393')
own=fast_end('codex-history-search-v2-')
causal=dict(exact_checkpoint=len(checkpoints)>=2,exact_fenced_enter=len(actions)==1,
            actual_preview_row=bool(row.get('proper') and row.get('history_match') and not row.get('label_match') and row.get('cwd') and snippet),
            name_and_snippet_visible_on_pty=shown,
            provider_and_inventory_still_held=bool(proof.get('held') and proof.get('inventory_held') and left.exists() and left.read_text()=='released'),
            monotonic_rendered_preview_state=bool(proof.get('monotonic') and case_times and other and own and min(case_times)<other<max(case_times)<proof['release_ms']<own))
short=analysis['runs']
candidate=[r for r in short if r['identity']['arm']=='candidate' and r['identity']['mode']=='unheld']
warm=[k['complete_ms'] for r in candidate for k in r['keys'] if k['mode'].startswith('typing-') and k['state']==k['query']]
max_ui=max((r['UI_acceptance_max_ms'] for r in candidate if r['UI_acceptance_max_ms'] is not None),default=float('inf'))
first=[r['keys'][0]['first_history_top_ms'] for r in candidate if r['keys']]
short_gates=dict(held_preview=all(causal.values()),valid_runs=len(short)==8 and all(not r['failure'] and not r['unknown_choices_frames'] and not r['unknown_labels_frames'] and r['lost']==0 for r in short),
                 history=len(first)==2 and first[0] is not None and first[0]<=100,ui=max_ui<16,
                 warm_final=len(warm)==6 and all(x is not None and x<=100 for x in warm),
                 parity=analysis['all_expected_exports'] and len(analysis['parity'])==2 and all(p['full_coverage'] and p['all_metadata_snippet_maps_equal'] and p['all_choice_orders_equal'] for p in analysis['parity'].values()),
                 eof_actions_geometry=all(r['EOF_after_fresh_done'] and r['final_target_exact_action_pass'] and r['stale_Enter_refused'] and list(r['geometry'])==['23'] and not r['false_empty'] and not r['authority_drift'] for r in short),
                 pre_eof_pin_coverage=all(any(c['name']=='preEOF-ID-stability' and c['pass_'] for c in r['checks']) for r in short),
                 held_FAST=all(r['held_FAST_proof'] and r['held_FAST_proof']['pass_'] for r in short if r['identity']['mode']=='held'),
                 typing=all(not k['coalesced_or_no_meaningful'] for r in candidate for k in r['keys'] if k['mode'].startswith('typing-') and len(k['state'])>=3))
out=dict(causal=causal,short=short_gates,pass_=all(short_gates.values()),first_history_ms=first,warm_final_ms=warm,max_ui_ms=max_ui if max_ui!=float('inf') else None)
(D/'app-preview-gates.json').write_text(json.dumps(out,indent=2)+'\n')
print(json.dumps(out,indent=2))
