import json,os,re
D=os.path.join(os.path.dirname(__file__),'results');events=[];busy=[];catalog=[]
for line in open(D+'/perf-ui-initial6ff.log'):
 parts=line.split(' ',3)
 if len(parts)<4:continue
 t,thread,kind,text=parts
 if kind.startswith('ui-') and text.startswith('{'):events.append(dict(t_ms=int(t),thread=thread,event=kind,detail=json.loads(text)))
 if kind=='bench-busy':busy.append(dict(t_ms=int(t),text=text.strip()))
 if kind=='ui-update-catalog-batch':catalog.append(dict(t_ms=int(t),text=text.strip()))
merges=[e for e in events if e['event']=='ui-initial-merge'];assert len(merges)==1
m=merges[0]['detail'];total=sum(m[x] for x in ['listed_set_ms','input_loop_ms','position_extend_ms','metadata_scan_clone_ms','reconcile_choice_ms']);labels=[e for e in events if e['event']=='ui-label-build'];result=dict(candidate='6ff54a7e14534e10472e6e9978827b7a828c50f7',events=events,initial_merge=m,nonoverlapping_phases_sum_ms=total,residual_ms=m['total_ms']-total,label_builds=labels,catalog_batch_events=catalog,ui_busy=busy,original_36_9ms_sample_has_no_internal_spans=True,claim='Newdiagnosticsampleattributessamecodepath, notretrospectiveexactsplitofold36.9ms. Initialfullmergeandlabelrebuildconfirmed;noUIinventorysort;not64Catalogbatch. Noalgorithmchange.')
json.dump(result,open(D+'/ui-initial6ff-analysis.json','w'),indent=2);print(json.dumps({k:v for k,v in result.items() if k not in ['events','catalog_batch_events']},indent=2))
