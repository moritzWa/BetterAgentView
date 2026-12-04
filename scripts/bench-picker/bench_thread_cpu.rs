//! Diagnostic only. Phase-boundary clocks; never called per row.
use std::time::Instant;
#[derive(Clone, Copy)]
struct Cpu { clock: Option<i128>, user_us: Option<i128>, sys_us: Option<i128>, nv: Option<i64>, ni: Option<i64> }
fn cpu() -> Cpu {
 unsafe {
  let mut t: libc::timespec = std::mem::zeroed();
  let clock = if libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID,&mut t)==0 {Some(t.tv_sec as i128*1_000_000_000+t.tv_nsec as i128)}else{None};
  let mut r: libc::rusage=std::mem::zeroed();let ok=libc::getrusage(libc::RUSAGE_THREAD,&mut r)==0;
  Cpu {clock,user_us:ok.then_some(r.ru_utime.tv_sec as i128*1_000_000+r.ru_utime.tv_usec as i128),sys_us:ok.then_some(r.ru_stime.tv_sec as i128*1_000_000+r.ru_stime.tv_usec as i128),nv:ok.then_some(r.ru_nvcsw as i64),ni:ok.then_some(r.ru_nivcsw as i64)}
 }
}
pub struct Span {name:&'static str,wall:Instant,start:Cpu,rows:usize,bytes:usize}
impl Span {
 pub fn new(name:&'static str)->Self {Self{name,wall:Instant::now(),start:cpu(),rows:0,bytes:0}}
 pub fn sizes(&mut self,rows:usize,bytes:usize){self.rows=rows;self.bytes=bytes;}
 pub fn finish(self,rows:usize,bytes:usize){let mut s=self;s.sizes(rows,bytes);}
}
impl Drop for Span {
 fn drop(&mut self){
  let end=cpu();let wall_ms=self.wall.elapsed().as_secs_f64()*1000.;
  let delta=|a:Option<i128>,b:Option<i128>,scale:f64|a.zip(b).map(|(a,b)|(b-a)as f64/scale);
  let clock_ms=delta(self.start.clock,end.clock,1_000_000.);let user_ms=delta(self.start.user_us,end.user_us,1000.);let sys_ms=delta(self.start.sys_us,end.sys_us,1000.);
  let tid=unsafe{libc::syscall(libc::SYS_gettid)};let nice=unsafe{libc::getpriority(libc::PRIO_PROCESS,tid as u32)};let policy=unsafe{libc::sched_getscheduler(0)};
  let stat=std::fs::read_to_string(format!("/proc/self/task/{tid}/stat")).ok();let schedstat=std::fs::read_to_string(format!("/proc/self/task/{tid}/schedstat")).ok();
  crate::perf!("bench-threadcpu","{}",serde_json::json!({"phase":self.name,"wall_ms":wall_ms,"thread_cpu_ms":clock_ms,"rusage_user_ms":user_ms,"rusage_sys_ms":sys_ms,"rows":self.rows,"bytes":self.bytes,"tid":tid,"nice":nice,"policy":policy,"task_stat":stat,"schedstat":schedstat,"voluntary_switches":self.start.nv.zip(end.nv).map(|(a,b)|b-a),"involuntary_switches":self.start.ni.zip(end.ni).map(|(a,b)|b-a)}));
 }
}
pub fn clock_probe(){
 unsafe{
  let mut res:libc::timespec=std::mem::zeroed();let rc=libc::clock_getres(libc::CLOCK_THREAD_CPUTIME_ID,&mut res);let mut values=Vec::new();for _ in 0..128 {values.push(cpu().clock);}
  let changes=values.windows(2).filter(|p|p[0]!=p[1]).count();let min_step=values.windows(2).filter_map(|p|p[0].zip(p[1])).map(|(a,b)|b-a).filter(|d|*d>0).min();
  let t=std::thread::current();crate::perf!("bench-cpu-probe","{}",serde_json::json!({"tid":libc::syscall(libc::SYS_gettid),"thread":t.name(),"clock_getres_rc":rc,"reported_resolution_ns":res.tv_sec as i128*1_000_000_000+res.tv_nsec as i128,"boundary_probe_calls":128,"positive_changes":changes,"observed_min_delta_ns":min_step,"clock_available":values[0].is_some(),"rusage_thread_available":cpu().user_us.is_some(),"debug_assertions":cfg!(debug_assertions),"target_arch":std::env::consts::ARCH,"target_os":std::env::consts::OS}));
 }
}
