import time,resource,pathlib,json
out=dict(thread_clock=vars(time.get_clock_info('thread_time')),rusage_thread=list(resource.getrusage(resource.RUSAGE_THREAD)),schedstat_exists=pathlib.Path('/proc/thread-self/schedstat').exists())
pathlib.Path('/home/cua/bench/results/stepcpu-capabilities.json').write_text(json.dumps(out,indent=2));print(out)
