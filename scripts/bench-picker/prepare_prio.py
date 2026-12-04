import pathlib
D=pathlib.Path(__file__).parent
for arm in ['base','global']:
 root=pathlib.Path('/Users/m/Code/agentview-app-prio-'+arm)
 p=root/'src/lib.rs';p.write_text(p.read_text()+'\npub mod bench_prio;\n')
 p=root/'src/main.rs';s=p.read_text();needle='    let _arc_dump=agentview::bench_arc::initialize();'
 # The stable pure observer currently names this guard from prepare_arc.
 if needle not in s:needle='    let _arc_dump=agentview::bench_arc::initialize();'
 assert needle in s;s=s.replace(needle,'    let _prio_dump=agentview::bench_prio::initialize();\n'+needle,1);p.write_text(s)
 p=root/'src/terminal.rs';s=p.read_text()
 for phase in ['whole-frame','terminal-draw','ui-render']:
  s=s.replace('crate::bench_arc::Span::new("'+phase+'")','crate::bench_prio::Span::new("'+phase+'",&app.hidden_filter,0,0)')
 needle='        let fresh_worker = thread::spawn(move || loop {';assert needle in s
 s=s.replace(needle,'''        let fresh_worker = thread::spawn(move || {
            crate::bench_prio::identity("fresh-worker-entry");
            loop {''',1)
 start=s.index('        let fresh_worker = thread::spawn');end=s.index('        let inventory_fresh_queue',start);part=s[start:end];i=part.rfind('        });');assert i>=0;part=part[:i]+'            }\n'+part[i:];s=s[:start]+part+s[end:]
 needle='        let worker = thread::spawn(move || {\n            let mut active:';assert needle in s
 extra=''
 if arm=='global':extra='            {let _change=crate::bench_prio::Span::new("global-priority-change","",0,0);crate::history_index::lower_worker_priority();}\n'
 s=s.replace(needle,'        let worker = thread::spawn(move || {\n'+extra+'            crate::bench_prio::identity("global-worker-entry");\n            let mut active:',1)
 for needle,name in [('                    RestorableJob::List(generation, indices, seed) => {','inventory-list-job'),('                    RestorableJob::Catalog(index) => {','inventory-catalog-job'),('                    RestorableJob::Fresh(mut request, sessions, errors) => {','inventory-fresh-final-job')]:
  assert needle in s;s=s.replace(needle,needle+'\n                        let _prio=crate::bench_prio::Span::new("'+name+'","",0,0);',1)
 needle='            let (sessions, errors) = fresh();';assert needle in s;s=s.replace(needle,'            let (sessions, errors) = {let _prio=crate::bench_prio::Span::new("fresh-provider-IO","",0,0);fresh()};',1);p.write_text(s)
 p=root/'src/app.rs';s=p.read_text();i=s.index('impl PickerInventorySeed');i=s.index('fn prepare(',i);j=s.index('{',i);s=s[:j+1]+'\n        let _prio=crate::bench_prio::Span::new("global-prepare","",0,0);'+s[j+1:];p.write_text(s)
 p=root/'src/picker_search.rs';s=p.read_text()
 def insert(name,line):
  global s
  i=s.index('fn '+name+'(');j=s.index('{',i);s=s[:j+1]+'\n'+line+s[j+1:]
 insert('run_with_prime','    crate::bench_prio::identity("picker-search-entry");')
 insert('fast','    let _prio=crate::bench_prio::Span::new("FAST-coordinator",&request.needle,request.generation,0);')
 insert('rank_rows','    let _prio=crate::bench_prio::Span::new("cache-rank",lowered,0,crate::bench_prio::provider(index));')
 insert('fast_eligible_answer','    let _prio=crate::bench_prio::Span::new("provider-query-rank-meta",needle,0,crate::bench_prio::provider(index));')
 insert('fast_metadata','    let _prio=crate::bench_prio::Span::new("PK-metadata","",0,crate::bench_prio::provider(index));')
 # Fetch+streamed row ranking share one phase. Never put clocks in the callback.
 a=s.index('    let fetched = index.fetch_rows(');b=s.index('    let Some(fetched) = fetched else',a);part=s[a:b];part=part.replace('    let fetched = index.fetch_rows(','    let fetched = {let _prio=crate::bench_prio::Span::new("native-fetch-stream-rank",needle,0,crate::bench_prio::provider(index));\n    index.fetch_rows(',1);assert part.rstrip().endswith('})?;');part=part.rstrip()[:-4]+'})?};\n';s=s[:a]+part+s[b:]
 needle='                let result = if deep {';assert needle in s;s=s.replace(needle,'                let result = {let _prio=crate::bench_prio::Span::new(if deep{"provider-DEEP"}else{"provider-FAST"},&request.needle,request.generation,crate::bench_prio::provider(index));\n                if deep {',1)
 a=s.index('                let result = {let _prio');b=s.index('                crate::perf!(',a);part=s[a:b];i=part.rfind('                };');assert i>=0;part=part[:i]+part[i:].replace('                };','                }};',1);s=s[:a]+part+s[b:]
 # Keep warm demotion; identify its own actual thread AFTER the existing call.
 needle='                crate::history_index::lower_worker_priority();';assert needle in s;s=s.replace(needle,needle+'\n                crate::bench_prio::identity("picker-warm-after-existing-demotion");',1);p.write_text(s)
 p=root/'src/history_index.rs';s=p.read_text();i=s.index('impl Worker');j=s.index('lower_worker_priority();',i);j+=len('lower_worker_priority();');s=s[:j]+'\n                crate::bench_prio::identity("maintenance-after-existing-demotion");'+s[j:];p.write_text(s)
 print(arm,'instrumented; production maintenance/warm demotion unchanged; fresh thread still UI-spawned first')
