#!/usr/bin/env python3
"""Manage only native Rust processes belonging to this checkout."""
import os,signal,subprocess,sys,time
from pathlib import Path
root=Path(__file__).resolve().parent.parent
local=Path(os.getenv('MIY_STATE_DIR',str(root/'.local'))).resolve()
binary=Path(os.getenv('MIY_BINARY',str(root/'target/debug/miy'))).resolve()
action=sys.argv[1]
names=sys.argv[2:] or ['serve','worker']
for name in names:
 if name not in ['serve','worker']:raise SystemExit('unknown service')
 pidfile=local/(name+'.pid')
 pid=int(pidfile.read_text()) if pidfile.exists() else None
 running=False
 if pid:
  result=subprocess.run(['ps','-p',str(pid),'-o','command='],capture_output=True,text=True)
  running=str(binary)+' '+name in result.stdout
 if action=='start':
  if running:print(name+' already running');continue
  with (local/(name+'.log')).open('a') as log:
   # Use the systemd launcher's credential policy. Its final exec keeps the PID.
   service_env={**os.environ, 'MIY_STATE_DIR':str(local), 'MIY_BINARY':str(binary)}
   child=subprocess.Popen(['bash',str(root/'scripts/run-service.sh'),name],cwd=root,env=service_env,
                          stdout=log,stderr=log,start_new_session=True)
  pidfile.write_text(str(child.pid));print(name+' started')
 elif action=='stop':
  if running:
   os.kill(pid,signal.SIGTERM)
   for _ in range(30):
    try:os.kill(pid,0)
    except ProcessLookupError:break
    time.sleep(.1)
  pidfile.unlink(missing_ok=True);print(name+' stopped')
 else:raise SystemExit('use start or stop')
