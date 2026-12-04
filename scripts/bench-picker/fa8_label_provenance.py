import json,pathlib
R=pathlib.Path('/home/cua/bench/results');r=json.load(open(R/'ui-fa8.json'));f=next(f for f in r['loading_frames'] if f['filter']=='lead');hidden={x['id']:x for x in json.load(open('/home/cua/.local/state/agentview/hidden-sessions.json'))['sessions']};out=[]
for id in f['top']:
 rec=hidden.get(id);assert rec,('not-in-hidden',id);label='\0'.join(str(rec.get(k) or '') for k in ['name','provider','id','cwd']);label=label.translate(str.maketrans('ABCDEFGHIJKLMNOPQRSTUVWXYZ','abcdefghijklmnopqrstuvwxyz'));out.append(dict(id=id,record=rec,metadata_contains_lead='lead' in label))
assert all(x['metadata_contains_lead'] for x in out);(R/'fa8-label-provenance.json').write_text(json.dumps(dict(frame=f,rows=out,note='Independent hidden metadata match. Provider enum encoding is not the display label; name/ID/cwd already establish match, exact app label contains same components.'),indent=2));print([(x['id'],x['metadata_contains_lead']) for x in out])
