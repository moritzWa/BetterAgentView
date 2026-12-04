//! Diagnostic only. Fixed-size in-memory operation boundaries, no hot I/O probes.
use std::{cell::RefCell,io::{BufWriter,Write},time::{SystemTime,UNIX_EPOCH}};
const CAPACITY:usize=8192;
#[derive(Clone,Copy,serde::Serialize)]
struct Stamp {wall_ns:u128,cpu_ns:i128}
fn stamp()->Stamp {let wall_ns=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();unsafe{let mut t:libc::timespec=std::mem::zeroed();let ok=libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID,&mut t)==0;Stamp{wall_ns,cpu_ns:if ok{t.tv_sec as i128*1_000_000_000+t.tv_nsec as i128}else{-1}}}}
#[derive(Clone,Copy,serde::Serialize)]
struct Record {name:&'static str,start:Stamp,end:Stamp,flags:u64,indexed:usize,candidates:usize}
thread_local!{static ROWS:RefCell<Vec<Record>>=RefCell::new(Vec::with_capacity(CAPACITY));static LOST:RefCell<usize>=const{RefCell::new(0)};static BUSY:RefCell<Option<Span>>=const{RefCell::new(None)};}
fn push(r:Record){ROWS.with(|rows|{let mut rows=rows.borrow_mut();if rows.len()<CAPACITY{rows.push(r)}else{LOST.with(|n|*n.borrow_mut()+=1)}})}
pub struct Span {name:&'static str,start:Stamp}
impl Span {pub fn new(name:&'static str)->Self{Self{name,start:stamp()}}}
impl Drop for Span {fn drop(&mut self){push(Record{name:self.name,start:self.start,end:stamp(),flags:0,indexed:0,candidates:0})}}
pub fn boundary(wait:bool){if wait{let s=BUSY.with(|b|b.borrow_mut().take());drop(s)}else{BUSY.with(|b|{let mut b=b.borrow_mut();if b.is_none(){*b=Some(Span::new("busy-envelope"))}})}}
pub fn frame_state(flags:u64,indexed:usize,candidates:usize){let s=stamp();push(Record{name:"frame-state",start:s,end:s,flags,indexed,candidates})}
pub struct DumpOnExit;
pub fn initialize()->DumpOnExit {ROWS.with(|_|{});LOST.with(|_|{});BUSY.with(|_|{});DumpOnExit}
impl Drop for DumpOnExit {fn drop(&mut self){boundary(true);let begin=stamp();let lost=LOST.with(|n|*n.borrow());if let Some(p)=std::env::var_os("AGENTVIEW_BENCH_UIOPS2"){if let Ok(f)=std::fs::File::create(p){let mut writer=BufWriter::with_capacity(256*1024,f);ROWS.with(|rows|{let _=serde_json::to_writer(&mut writer,&*rows.borrow());});let _=writer.flush();let end=stamp();let mut res:libc::timespec=unsafe{std::mem::zeroed()};let rc=unsafe{libc::clock_getres(libc::CLOCK_THREAD_CPUTIME_ID,&mut res)};if let Some(p)=std::env::var_os("AGENTVIEW_BENCH_UIOPS2_SUMMARY"){if let Ok(f)=std::fs::File::create(p){let mut w=BufWriter::new(f);let _=serde_json::to_writer(&mut w,&serde_json::json!({"dump_start":begin,"dump_end":end,"lost_records":lost,"capacity":CAPACITY,"reported_resolution_ns":res.tv_sec as i128*1_000_000_000+res.tv_nsec as i128,"clock_getres_rc":rc,"debug":cfg!(debug_assertions),"arch":std::env::consts::ARCH,"dump_after_main_body":true}));let _=w.flush();}}}}}}
