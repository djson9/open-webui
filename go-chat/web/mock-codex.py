#!/usr/bin/env python3
"""Deterministic, server-authenticated stdio peer for local tests."""
import json
import os
import sys
import time
from pathlib import Path

isolated = 'cli_auth_credentials_store="file"' in sys.argv
home = Path(os.environ['CODEX_HOME'])
assert sys.argv[sys.argv.index('--forced-login-method') + 1] == 'chatgpt'
assert not {'GOOGLE_CLIENT_SECRET', 'OPENAI_API_KEY', 'CODEX_ACCESS_TOKEN'} & os.environ.keys()
if isolated:
    assert home != Path.home()
    assert Path.cwd() == Path.home() / 'work'
    assert os.environ['TMPDIR'] == str(Path.home() / 'tmp')
    assert os.environ['CODEX_SQLITE_HOME'] == str(Path.home() / 'state')
    assert not any(k.startswith('MCP_TOKEN_') for k in os.environ)
    assert not any(arg.startswith('mcp_servers.') and not arg.endswith('.enabled=false') for arg in sys.argv)
    assert 'memories' in sys.argv and 'plugins' in sys.argv and 'apps' in sys.argv


def send(**msg):
    print(json.dumps(msg), flush=True)


history = []
confirmed = False
for line in sys.stdin:
    r = json.loads(line)
    if 'id' not in r:
        continue
    method = r.get('method')
    args = r['params']
    assert not method.startswith('account/login')
    if method == 'initialize':
        assert args['capabilities']['experimentalApi'] == isolated
    if isolated:
        assert method not in ['thread/resume', 'thread/compact/start']
        if method == 'thread/start':
            assert args['ephemeral'] and args['isolatedDynamicTools']
            assert args['environments'] == [] and args['dynamicTools'] == []
            assert args['approvalPolicy'] == 'never' and args['sandbox'] == 'read-only'
            assert args['baseInstructions'] and args['developerInstructions']
            assert 'threadId' not in args
            confirmed = not (home / 'fixture-unsupported').exists()
        if method in ['thread/inject_items', 'turn/start']:
            assert confirmed and not (home / 'fixture-network').exists()
    if method == 'thread/inject_items':
        history = args['items']
    if method == 'turn/start' and (home / 'fixture-rejected').exists():
        send(id=r['id'], error={'message': 'private CLI error for alex@example.org'})
        continue
    result = {
        'account/read': {'account': None if (home / 'fixture-signed-out').exists()
                         else {'type': 'chatgpt', 'email': 'fixture-owner@example.org'}},
        'model/list': {'data': [{'model': 'gpt-5.4', 'isDefault': True}, {'model': 'gpt-5.4-mini'}]},
        'thread/start': {'thread': {'id': 'test', 'ephemeral': isolated, 'path': None},
                         'modelProvider': 'openai', 'approvalPolicy': 'never',
                         'sandbox': {'type': 'readOnly', 'networkAccess': (home / 'fixture-network').exists()},
                         'isolatedDynamicTools': confirmed, 'instructionSources': []},
        'thread/resume': {'thread': {'id': 'test'}}
    }.get(method, {})
    send(id=r['id'], result=result)
    if method == 'turn/start':
        text = args['input'][0].get('text', '')
        if text.startswith('Summarize this conversation'):
            reply = 'Short recap for the test.'
        elif text == 'Inspect isolated context':
            reply = json.dumps(history, separators=(',', ':'))
        elif 'weekend' in text:
            reply = ('**Three ideas for the weekend**\n\n1. Explore the riverside trail before breakfast.'
                     '\n2. Visit the makers’ market for lunch.\n3. Take the ferry home at sunset.')
        else:
            reply = 'Here is a quick example.\n\n```rust\nlet n = 42;\n```'
        if text == 'Inspect isolated context':
            send(method='item/agentMessage/delta', params={'delta': reply})
        else:
            for word in reply.split(' '):
                send(method='item/agentMessage/delta', params={'delta': word + ' '})
                time.sleep(.12)
    elif method == 'thread/compact/start':
        time.sleep(.7)
    else:
        continue
    send(method='turn/completed', params={'turn': {'status': 'completed'}})
