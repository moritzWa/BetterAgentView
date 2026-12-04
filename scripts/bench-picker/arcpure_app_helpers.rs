    // Pure UI geometry from the already drawn cached needle. No App search method.
    fn bench_arc_page_len(&self,needle:&str)->usize {if needle.trim().chars().count()>=3 {(self.hidden_picker_rows/HIDDEN_PICKER_LINES_PER_TEXT_RESULT).clamp(1,HIDDEN_PICKER_PAGE_SIZE)}else{self.hidden_picker_rows.clamp(1,HIDDEN_PICKER_MAX_LINES)}}
    fn bench_arc_cache_valid(&self,c:&ChoicesCache)->bool {c.key.epoch==self.picker_epoch.get()&&c.key.work_only==self.work_only&&c.key.sizes==(self.open_candidates.len(),self.hidden_candidates.len(),self.restorable.len(),self.transcripts_lower.len(),self.hidden_ids.len())&&c.order.len()<=self.open_candidates.len()+self.hidden_candidates.len()}
    // Harness-only: borrow the exact caches already prepared by the real draw.
    // Never call picker_needle/hidden_choices/with_choice_order/with_label_haystacks.
    pub(crate) fn bench_arc_frame(&self) {
        if self.overlay!=Overlay::HiddenPicker{return}
        let typed=self.hidden_filter.as_str();let search=self.picker_search.borrow();let generation=search.as_ref().map(|s|s.generation());let current=generation.is_some()&&self.picker_answer_generation==generation;
        let matches=self.indexed_matches.borrow();let same=matches.as_ref().filter(|(q,_)|q==typed);let indexed=same.map_or(0,|(_,m)|m.len());
        let cache=self.choices_cache.borrow();let choices=cache.as_ref().filter(|c|self.bench_arc_cache_valid(c));
        let labels=self.label_haystacks.borrow();let hay=labels.as_ref().filter(|(epoch,hay)|*epoch==self.candidates_epoch.get()&&hay.len()==self.open_candidates.len()+self.hidden_candidates.len()).map(|(_,hay)|hay.as_slice());
        let mut label=false;let mut history=false;let total=self.open_candidates.len()+self.hidden_candidates.len();let mut shape_ok=true;
        if !typed.is_empty(){if let (Some(choices),Some(hay))=(choices,hay){for &p in choices.order.iter().take(10){let Some(h)=hay.get(p)else{shape_ok=false;break};if p>=total{shape_ok=false;break}let r=self.candidate_at(p);let l=h.contains(typed);label|=l;history|=!l&&same.map_or(false,|(_,m)|m.contains_key(&r.id));}}}
        if let Some(c)=choices{if c.order.get(self.hidden_selection).map_or(!c.order.is_empty(),|&p|p>=total){shape_ok=false}}
        let needle=choices.map_or("",|c|c.key.needle.as_str());let choice_known=choices.is_some()&&shape_ok;let label_known=(typed.is_empty()||hay.is_some())&&shape_ok;if !shape_ok{label=false;history=false}
        let complete=choice_known&&(typed.is_empty()||(label_known&&needle==typed&&(typed.trim().len()<3||(current&&self.bench_answer_complete.get()&&same.is_some()))));let drained=self.priority_metadata.as_ref().map_or(true,|p|p.rows.is_empty());
        let (late_history,late_label)=crate::bench_arc::with_late(|late|{let h=late.map_or(false,|id|same.map_or(false,|(_,m)|m.contains_key(id)));let l=late.and_then(|id|self.catalog_positions.get(id)).map_or(false,|(open,n)|{let p=if *open{*n}else{self.open_candidates.len()+*n};hay.and_then(|hay|hay.get(p)).map_or(false,|s|s.contains(typed))});(h,l)});
        let flags=u64::from(current)|(u64::from(self.restorable_loading)<<1)|(u64::from(complete)<<2)|(u64::from(complete&&!self.restorable_loading)<<3)|(1<<4)|(u64::from(label)<<5)|(u64::from(history)<<6)|(u64::from(drained)<<7)|(u64::from(self.picker_search_pending())<<8)|(u64::from(late_history)<<9)|(u64::from(late_label)<<10)|(u64::from(label_known)<<11)|(u64::from(choice_known)<<12);
        let selected=choices.and_then(|c|c.order.get(self.hidden_selection)).filter(|&&p|p<total).map_or("",|&p|self.candidate_at(p).id.as_str());let page_len=self.bench_arc_page_len(needle);let page_start=self.hidden_selection/page_len*page_len;
        crate::bench_arc::frame([crate::bench_arc::now_us(),generation.unwrap_or(0),flags,(self.open_candidates.len()+self.hidden_candidates.len())as u64,indexed as u64,self.hidden_selection as u64,page_start as u64,page_len as u64,choices.map_or(0,|c|c.order.len())as u64],selected,typed,needle);
    }
    fn bench_first_current_history_position(&self)->Option<usize>{
        if self.overlay!=Overlay::HiddenPicker||self.hidden_filter.len()<3||self.priority_metadata.as_ref().map_or(false,|p|!p.rows.is_empty()){return None}
        let search=self.picker_search.borrow();if search.as_ref().map(|s|s.generation()).filter(|g|Some(*g)==self.picker_answer_generation).is_none(){return None}
        let matches=self.indexed_matches.borrow();let (_,hits)=matches.as_ref().filter(|(q,_)|q==&self.hidden_filter)?;
        let cache=self.choices_cache.borrow();let choices=cache.as_ref().filter(|c|self.bench_arc_cache_valid(c)&&c.key.needle==self.hidden_filter)?;
        let labels=self.label_haystacks.borrow();let (_,hay)=labels.as_ref().filter(|(epoch,hay)|*epoch==self.candidates_epoch.get()&&hay.len()==self.open_candidates.len()+self.hidden_candidates.len())?;
        for (ordinal,&p) in choices.order.iter().enumerate(){let h=hay.get(p)?;if p>=self.open_candidates.len()+self.hidden_candidates.len(){return None}let r=self.candidate_at(p);if hits.contains_key(&r.id)&&!h.contains(&self.hidden_filter)&&self.restorable.get(&r.id).map_or(false,|source|Some(source.name.as_str())==r.name.as_deref()&&!source.cwd.as_os_str().is_empty()){return Some(ordinal)}}None
    }
    fn bench_arc_proof(&self,kind:&'static str)->crate::bench_arc::Proof{
        let typed=self.hidden_filter.as_str();let search=self.picker_search.borrow();let generation=search.as_ref().map(|s|s.generation());let current=generation.is_some()&&generation==self.picker_answer_generation;
        let matches=self.indexed_matches.borrow();let same=matches.as_ref().filter(|(q,_)|q==typed);let complete=typed.len()<3||(current&&same.is_some()&&self.bench_answer_complete.get());
        let cache=self.choices_cache.borrow();let choices=cache.as_ref().filter(|c|self.bench_arc_cache_valid(c));let labels=self.label_haystacks.borrow();let hay=labels.as_ref().filter(|(epoch,hay)|*epoch==self.candidates_epoch.get()&&hay.len()==self.open_candidates.len()+self.hidden_candidates.len()).map(|(_,hay)|hay.as_slice());
        let cached_needle=choices.map_or("",|c|c.key.needle.as_str());let page_len=self.bench_arc_page_len(cached_needle);let page_start=self.hidden_selection/page_len*page_len;
        let page_ready=choices.map_or(false,|c|c.key.needle==typed&&c.order.iter().skip(page_start).take(page_len).all(|&p|p<self.open_candidates.len()+self.hidden_candidates.len()))&&(typed.is_empty()||hay.is_some());
        let page=choices.filter(|_|page_ready).map_or_else(Vec::new,|choices|choices.order.iter().skip(page_start).take(page_len).map(|&p|{let r=self.candidate_at(p);let source=self.restorable.get(&r.id);let hit=same.and_then(|(_,m)|m.get(&r.id));crate::bench_arc::PageRow{id:r.id.clone(),name:r.name.clone(),cwd:source.map(|s|s.cwd.to_string_lossy().into_owned()),snippet:hit.map(|h|h.snippet.clone()),history_match:hit.is_some(),label_match:hay.and_then(|h|h.get(p)).map_or(false,|h|h.contains(typed)),proper:hay.is_some()&&source.map_or(false,|s|Some(s.name.as_str())==r.name.as_deref()&&!s.cwd.as_os_str().is_empty())&&hit.is_some()}}).collect());
        crate::bench_arc::Proof{kind,t_ms:crate::bench_arc::now_us()as f64/1000.,selected:choices.and_then(|c|c.order.get(self.hidden_selection)).filter(|&&p|p<self.open_candidates.len()+self.hidden_candidates.len()).map_or_else(String::new,|&p|self.candidate_at(p).id.clone()),filter:typed.into(),needle:choices.map_or_else(String::new,|c|c.key.needle.clone()),generation:generation.unwrap_or(0),current:current&&page_ready,initial_loading:self.restorable_loading,search_complete:complete&&page_ready,selection:self.hidden_selection,indexed_count:same.map_or(0,|(_,m)|m.len()),page_start,page}
    }
    pub(crate) fn bench_arc_control(&self){
        let Some((req,kind))=crate::bench_arc::command()else{return};
        if kind==1 {
            // A final zero-change priority drain need not trigger a new draw.
            // Wait here without scanning; the single request is executed once after drain.
            if self.priority_metadata.as_ref().map_or(false,|p|!p.rows.is_empty()){return}
            let cache=self.choices_cache.borrow();if !cache.as_ref().map_or(false,|c|self.bench_arc_cache_valid(c)&&c.key.needle==self.hidden_filter){return}
            let labels=self.label_haystacks.borrow();if !labels.as_ref().map_or(false,|(epoch,hay)|*epoch==self.candidates_epoch.get()&&hay.len()==self.open_candidates.len()+self.hidden_candidates.len()){return}
        }
        let position=match kind {1=>self.bench_first_current_history_position(),2=>{crate::bench_arc::proof(self.bench_arc_proof("checkpoint"));Some(self.hidden_selection)},3=>{let m=self.indexed_matches.borrow();let cache=self.choices_cache.borrow();if let(Some((q,m)),Some(c))=(m.as_ref(),cache.as_ref().filter(|c|self.bench_arc_cache_valid(c)&&c.key.needle==self.hidden_filter)){let hits=m.iter().map(|(id,h)|(id.clone(),h.distance,h.partial,h.created_ms,h.snippet.clone())).collect();let ids=c.order.iter().map(|&p|self.candidate_at(p).id.clone()).collect();crate::bench_arc::export(crate::bench_arc::Export{query:q.clone(),hits,ids});}Some(self.hidden_selection)},4=>crate::bench_arc::with_late(|id|{let id=id?;let cache=self.choices_cache.borrow();let c=cache.as_ref().filter(|c|self.bench_arc_cache_valid(c))?;c.order.iter().position(|&p|p<self.open_candidates.len()+self.hidden_candidates.len()&&self.candidate_at(p).id==id)}),_=>None};
        let cache=self.choices_cache.borrow();let id=position.and_then(|n|cache.as_ref().filter(|c|self.bench_arc_cache_valid(c)).and_then(|c|c.order.get(n))).filter(|&&p|p<self.open_candidates.len()+self.hidden_candidates.len()).map(|&p|self.candidate_at(p).id.as_str());crate::bench_arc::respond(req,position,id);
    }
