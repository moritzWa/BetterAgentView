    // Harness-only fixed numeric frame. No JSON or proof strings on this path.
    pub(crate) fn bench_arc_frame(&self) {
        if self.overlay!=Overlay::HiddenPicker{return}
        let typed=self.hidden_filter.as_str();
        let search=self.picker_search.borrow();let generation=search.as_ref().map(|s|s.generation());let current=generation.is_some()&&self.picker_answer_generation==generation;
        let matches=self.indexed_matches.borrow();let same=matches.as_ref().filter(|(q,_)|q==typed);let indexed=same.map_or(0,|(_,m)|m.len());
        let needle=matches.as_ref().filter(|(q,_)|q!=typed&&search.as_ref().map_or(false,|s|s.is_pending(Some(q)))).map_or(typed,|(q,_)|q.as_str());
        drop(search);
        let mut label=false;let mut history=false;
        self.with_choice_order(|order|self.with_label_haystacks(|hay|{for &p in order.iter().take(10){let r=self.candidate_at(p);let l=!typed.is_empty()&&hay[p].contains(typed);label|=l;history|=!l&&same.map_or(false,|(_,m)|m.contains_key(&r.id));}}));
        let complete=typed.trim().len()<3||(current&&self.bench_answer_complete.get()&&same.is_some());let drained=self.priority_metadata.as_ref().map_or(true,|p|p.rows.is_empty());
        let (late_history,late_label)=crate::bench_arc::with_late(|late|{let h=late.map_or(false,|id|same.map_or(false,|(_,m)|m.contains_key(id)));let l=late.and_then(|id|self.catalog_positions.get(id)).map_or(false,|(open,n)|{let p=if *open{*n}else{self.open_candidates.len()+*n};self.with_label_haystacks(|hay|hay.get(p).map_or(false,|s|s.contains(typed)))});(h,l)});
        let flags=u64::from(current)|(u64::from(self.restorable_loading)<<1)|(u64::from(complete)<<2)|(u64::from(complete&&!self.restorable_loading)<<3)|(1<<4)|(u64::from(label)<<5)|(u64::from(history)<<6)|(u64::from(drained)<<7)|(u64::from(self.picker_search_pending())<<8)|(u64::from(late_history)<<9)|(u64::from(late_label)<<10);
        let selected=self.hidden_choice_at(self.hidden_selection).map_or("",|r|r.id.as_str());let page_len=self.hidden_rows_per_page(self.hidden_picker_rows).max(1);let page_start=self.hidden_selection/page_len*page_len;
        crate::bench_arc::frame([crate::bench_arc::now_us(),generation.unwrap_or(0),flags,(self.open_candidates.len()+self.hidden_candidates.len())as u64,indexed as u64,self.hidden_selection as u64,page_start as u64,page_len as u64,self.hidden_choice_count()as u64],selected,typed,needle);
    }
    fn bench_first_current_history_position(&self)->Option<usize>{
        if self.overlay!=Overlay::HiddenPicker||self.hidden_filter.len()<3||self.priority_metadata.as_ref().map_or(false,|p|!p.rows.is_empty()){return None}
        let search=self.picker_search.borrow();if search.as_ref().map(|s|s.generation())!=self.picker_answer_generation{return None}drop(search);
        let matches=self.indexed_matches.borrow();let (_,hits)=matches.as_ref().filter(|(q,_)|q==&self.hidden_filter)?;
        self.with_choice_order(|order|self.with_label_haystacks(|hay|order.iter().position(|&p|{let r=self.candidate_at(p);hits.contains_key(&r.id)&&!hay[p].contains(&self.hidden_filter)&&self.restorable.get(&r.id).map_or(false,|source|Some(source.name.as_str())==r.name.as_deref()&&!source.cwd.as_os_str().is_empty())})))
    }
    fn bench_arc_proof(&self,kind:&'static str)->crate::bench_arc::Proof{
        let typed=self.hidden_filter.as_str();let search=self.picker_search.borrow();let generation=search.as_ref().map(|s|s.generation());let current=generation.is_some()&&generation==self.picker_answer_generation;drop(search);
        let matches=self.indexed_matches.borrow();let same=matches.as_ref().filter(|(q,_)|q==typed);let complete=typed.len()<3||(current&&same.is_some()&&self.bench_answer_complete.get());let page_len=self.hidden_rows_per_page(self.hidden_picker_rows).max(1);let page_start=self.hidden_selection/page_len*page_len;
        let page=self.with_choice_order(|order|self.with_label_haystacks(|hay|order.iter().skip(page_start).take(page_len).map(|&p|{let r=self.candidate_at(p);let source=self.restorable.get(&r.id);let hit=same.and_then(|(_,m)|m.get(&r.id));crate::bench_arc::PageRow{id:r.id.clone(),name:r.name.clone(),cwd:source.map(|s|s.cwd.to_string_lossy().into_owned()),snippet:hit.map(|h|h.snippet.clone()),history_match:hit.is_some(),label_match:hay[p].contains(typed),proper:source.map_or(false,|s|Some(s.name.as_str())==r.name.as_deref()&&!s.cwd.as_os_str().is_empty())&&hit.is_some()}}).collect()));
        crate::bench_arc::Proof{kind,t_ms:crate::bench_arc::now_us()as f64/1000.,selected:self.hidden_choice_at(self.hidden_selection).map_or_else(String::new,|r|r.id.clone()),filter:typed.into(),needle:typed.into(),generation:generation.unwrap_or(0),current,initial_loading:self.restorable_loading,search_complete:complete,selection:self.hidden_selection,indexed_count:same.map_or(0,|(_,m)|m.len()),page_start,page}
    }
    pub(crate) fn bench_arc_control(&self){
        let Some((req,kind))=crate::bench_arc::command()else{return};
        let position=match kind {1=>self.bench_first_current_history_position(),2=>{crate::bench_arc::proof(self.bench_arc_proof("checkpoint"));Some(self.hidden_selection)},3=>{let m=self.indexed_matches.borrow();if let Some((q,m))=m.as_ref(){let hits=m.iter().map(|(id,h)|(id.clone(),h.distance,h.partial,h.created_ms,h.snippet.clone())).collect();let ids=self.with_choice_order(|order|order.iter().map(|&p|self.candidate_at(p).id.clone()).collect());crate::bench_arc::export(crate::bench_arc::Export{query:q.clone(),hits,ids});}Some(self.hidden_selection)},4=>std::env::var("AGENTVIEW_BENCH_LATE_ID").ok().and_then(|id|self.hidden_choice_position(&id)),_=>None};
        let id=position.and_then(|n|self.hidden_choice_at(n)).map(|r|r.id.as_str());crate::bench_arc::respond(req,position,id);
    }
