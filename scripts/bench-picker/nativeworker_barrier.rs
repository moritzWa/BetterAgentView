static NW_HOLD:AtomicBool=AtomicBool::new(false);
static NW_GATE:(std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,std::sync::Condvar)=(std::sync::Mutex::new(None),std::sync::Condvar::new());
pub(crate) fn nw_arm()->std::sync::mpsc::Receiver<()>{let(tx,rx)=std::sync::mpsc::channel();*NW_GATE.0.lock().unwrap()=Some(tx);NW_HOLD.store(true,Ordering::SeqCst);rx}
pub(crate) fn nw_release(){NW_HOLD.store(false,Ordering::SeqCst);*NW_GATE.0.lock().unwrap()=None;NW_GATE.1.notify_all();}
pub(super) fn nw_hook(){if !NW_HOLD.load(Ordering::SeqCst){return;}let mut gate=NW_GATE.0.lock().unwrap();if let Some(tx)=gate.as_ref(){let _=tx.send(());}while NW_HOLD.load(Ordering::SeqCst){let result=NW_GATE.1.wait_timeout(gate,Duration::from_secs(10)).unwrap();gate=result.0;if result.1.timed_out(){NW_HOLD.store(false,Ordering::SeqCst);break;}}}
