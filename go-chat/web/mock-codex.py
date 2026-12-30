#!/usr/bin/env python3
"""Deterministic stdio peer for the isolated browser tests."""
import json,sys,time
def send(**msg): print(json.dumps(msg),flush=True)
for line in sys.stdin:
 r=json.loads(line)
 if 'id' not in r:continue
 m=r.get('method')
 result={'account/read':{'account':{'type':'chatgpt'}},'model/list':{'data':[{'model':'gpt-5.4','isDefault':True},{'model':'gpt-5.4-mini'}]},'thread/start':{'thread':{'id':'test'}},'thread/resume':{'thread':{'id':'test'}}}.get(m,{})
 send(id=r['id'],result=result)
 if m in ['turn/start','thread/compact/start']:
  text=r['params'].get('input',[{}])[0].get('text','')
  if m=='turn/start':
   reply='**Three ideas for the weekend**\n\n1. Explore the riverside trail before breakfast.\n2. Visit the makers’ market for lunch.\n3. Take the ferry home at sunset.' if 'weekend' in text else 'Here is a quick example.\n\n```rust\nlet n = 42;\n```'
   for word in reply.split(' '):
    send(method='item/agentMessage/delta',params={'delta':word+' '})
    time.sleep(.12)
  else:time.sleep(.7)
  send(method='turn/completed',params={'turn':{'status':'completed'}})
