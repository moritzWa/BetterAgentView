//! Isolated exact190 diagnostic. Buffered operation boundaries, no per-row or /proc sampling.
use std::{cell::RefCell,io::{self,Write,IoSlice},time::{SystemTime,UNIX_EPOCH}};
#[derive(Clone,Copy,serde::Serialize)]
struct Stamp {wall_ns:u128,cpu_ns:i128,user_us:i128,sys_us:i128,nv:i64,ni:i64}
fn stamp()->Stamp { unsafe {let mut t:libc::timespec=std::mem::zeroed();let rc=libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID,&mut t);let mut r:libc::rusage=std::mem::zeroed();let rr=libc::getrusage(libc::RUSAGE_THREAD,&mut r);Stamp{wall_ns:SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),cpu_ns:if rc==0{t.tv_sec as i128*1_000_000_000+t.tv_nsec as i128}else{-1},user_us:if rr==0{r.ru_utime.tv_sec as i128*1_000_000+r.ru_utime.tv_usec as i128}else{-1},sys_us:if rr==0{r.ru_stime.tv_sec as i128*1_000_000+r.ru_stime.tv_usec as i128}else{-1},nv:r.ru_nvcsw as i64,ni:r.ru_nivcsw as i64}}}
#[derive(serde::Serialize)]
struct Record {name:&'static str,start:Stamp,end:Stamp,bytes:u64,calls:u64}
thread_local!{static ROWS:RefCell<Vec<Record>>=RefCell::new(Vec::with_capacity(512));static BUSY:RefCell<Option<Span>>=const{RefCell::new(None)};static DRAW:RefCell<bool>=const{RefCell::new(false)};static IO:RefCell<Vec<Record>>=RefCell::new(Vec::with_capacity(3));}
pub struct Span {name:&'static str,start:Stamp}
impl Span {pub fn new(name:&'static str)->Self{Self{name,start:stamp()}}}
impl Drop for Span {fn drop(&mut self){let end=stamp();ROWS.with(|r|r.borrow_mut().push(Record{name:self.name,start:self.start,end,bytes:0,calls:1}));}}
pub fn boundary(wait:bool){if wait {let busy=BUSY.with(|b|b.borrow_mut().take());drop(busy);flush();}else{BUSY.with(|b|{let mut b=b.borrow_mut();if b.is_none(){*b=Some(Span::new("busy-envelope"));}})}}
fn flush(){let rows=ROWS.with(|r|std::mem::replace(&mut*r.borrow_mut(),Vec::with_capacity(512)));if rows.is_empty(){return}let start=stamp();if let Some(p)=std::env::var_os("AGENTVIEW_BENCH_UIOPS"){if let Ok(mut f)=std::fs::OpenOptions::new().create(true).append(true).open(p){for r in rows {let _=serde_json::to_writer(&mut f,&r);let _=f.write_all(b"\n");}let end=stamp();let r=Record{name:"diagnostic-emission",start,end,bytes:0,calls:1};let _=serde_json::to_writer(&mut f,&r);let _=f.write_all(b"\n");}}}
pub fn begin_draw(){DRAW.with(|d|*d.borrow_mut()=true);IO.with(|r|r.borrow_mut().clear());}
pub fn end_draw(){DRAW.with(|d|*d.borrow_mut()=false);IO.with(|r|ROWS.with(|rows|rows.borrow_mut().extend(r.borrow_mut().drain(..))));}
fn io_done(name:&'static str,start:Stamp,bytes:usize){let end=stamp();if DRAW.with(|d|*d.borrow()){IO.with(|r|{let mut r=r.borrow_mut();if let Some(v)=r.iter_mut().find(|v|v.name==name){ // aggregate elapsed CPU/wall, not first-to-last gaps
v.end.wall_ns+=end.wall_ns-start.wall_ns;v.end.cpu_ns+=end.cpu_ns-start.cpu_ns;v.end.user_us+=end.user_us-start.user_us;v.end.sys_us+=end.sys_us-start.sys_us;v.end.nv+=end.nv-start.nv;v.end.ni+=end.ni-start.ni;v.bytes+=bytes as u64;v.calls+=1;
}else{r.push(Record{name,start,end,bytes:bytes as u64,calls:1});}})}}
pub struct Output(pub io::Stdout);
impl Write for Output {fn write(&mut self,b:&[u8])->io::Result<usize>{let s=stamp();let r=self.0.write(b);io_done("backend-write-aggregate",s,r.as_ref().copied().unwrap_or(0));r}fn write_vectored(&mut self,b:&[IoSlice<'_>])->io::Result<usize>{let s=stamp();let r=self.0.write_vectored(b);io_done("backend-writev-aggregate",s,r.as_ref().copied().unwrap_or(0));r}fn flush(&mut self)->io::Result<()>{let s=stamp();let r=self.0.flush();io_done("backend-flush-aggregate",s,0);r}}
pub fn probe(){let mut res:libc::timespec=unsafe{std::mem::zeroed()};let rc=unsafe{libc::clock_getres(libc::CLOCK_THREAD_CPUTIME_ID,&mut res)};crate::perf!("bench-uiops-probe","rc={} resolution_ns={} arch={} debug={} initial={}",rc,res.tv_sec as i128*1_000_000_000+res.tv_nsec as i128,std::env::consts::ARCH,cfg!(debug_assertions),serde_json::to_string(&stamp()).unwrap());}
