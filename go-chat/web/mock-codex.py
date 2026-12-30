#!/usr/bin/env python3
"""Deterministic stdio peer for the isolated browser tests."""
import json
import os
import sys
import time
from pathlib import Path

private = 'cli_auth_credentials_store="file"' in sys.argv
home = Path(os.environ['CODEX_HOME'])
linked = home / 'fixture-linked'
if private:
    assert home == Path.home() / '.codex'
    assert Path.cwd() == Path.home() / 'work'
    assert os.environ['TMPDIR'] == str(Path.home() / 'tmp')
    assert not any(k.startswith('MCP_TOKEN_') for k in os.environ)
    assert not any(arg.startswith('mcp_servers.') for arg in sys.argv)


def send(**msg):
    print(json.dumps(msg), flush=True)


for line in sys.stdin:
    r = json.loads(line)
    if 'id' not in r:
        continue
    method = r.get('method')
    if method == 'account/login/start':
        assert private and r['params']['type'] == 'chatgptDeviceCode'
        send(id=r['id'], result={'type': 'chatgptDeviceCode', 'loginId': 'demo',
                                 'verificationUrl': 'https://auth.openai.com/codex/device',
                                 'userCode': 'DEMO-ONLY'})
        time.sleep(3)
        linked.touch()
        send(method='account/login/completed', params={'loginId': 'demo', 'success': True})
        continue
    signed_in = not private or linked.is_file()
    if method in ['model/list', 'thread/start', 'thread/resume', 'turn/start']:
        assert signed_in
    result = {
        'account/read': {'account': {'type': 'chatgpt'} if signed_in else None},
        'model/list': {'data': [{'model': 'gpt-5.4', 'isDefault': True}, {'model': 'gpt-5.4-mini'}]},
        'thread/start': {'thread': {'id': 'test'}},
        'thread/resume': {'thread': {'id': 'test'}}
    }.get(method, {})
    send(id=r['id'], result=result)
    if method == 'turn/start':
        text = r['params']['input'][0].get('text', '')
        reply = ('**Three ideas for the weekend**\n\n1. Explore the riverside trail before breakfast.'
                 '\n2. Visit the makers’ market for lunch.\n3. Take the ferry home at sunset.'
                 if 'weekend' in text else 'Here is a quick example.\n\n```rust\nlet n = 42;\n```')
        for word in reply.split(' '):
            send(method='item/agentMessage/delta', params={'delta': word + ' '})
            time.sleep(.12)
    elif method == 'thread/compact/start':
        time.sleep(.7)
    else:
        continue
    send(method='turn/completed', params={'turn': {'status': 'completed'}})
