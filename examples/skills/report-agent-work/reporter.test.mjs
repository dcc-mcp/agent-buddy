import assert from 'node:assert/strict';
import { once } from 'node:events';
import http from 'node:http';
import test from 'node:test';
import { connectReporter } from './reporter.mjs';

test('one opt-in probe; use advertised actions only; stop reporting after a rejected POST', async () => {
  const requests = [], seen = [];
  const server = http.createServer(async (req, res) => {
    requests.push(req.url);
    if (req.url === '/v1/health') return res.end(JSON.stringify({service:'agent-buddy', protocol_version:1, ok:true, event_types:['progress']}));
    let body=''; for await (const chunk of req) body+=chunk;
    seen.push(JSON.parse(body)); res.writeHead(seen.length===1 ? 200 : 400).end();
  });
  server.listen(0, '127.0.0.1'); await once(server,'listening');
  const base = `http://127.0.0.1:${server.address().port}`;
  const event = {type:'progress',agent_id:'batch',task_id:'inventory',completed:1,unit:'rows',status:'running'};
  try {
    for (const env of [{},{AGENT_BUDDY_HTTP_URL:base,AGENT_BUDDY_DISABLE:'true'},{AGENT_BUDDY_HTTP_URL:base+'/other'}]) {
      assert.equal(await (await connectReporter(env))(event), false);
    }
    assert.deepEqual(requests, []);
    const report = await connectReporter({AGENT_BUDDY_HTTP_URL:base});
    assert.equal(await report({type:'action'}), false); // not advertised
    assert.equal(await report(event),true);
    assert.equal(await report(event),false);
    assert.equal(await report(event),false);
    assert.deepEqual(requests,['/v1/health','/v1/emit','/v1/emit']);
    assert.deepEqual(seen,[event,event]);
  } finally { server.closeAllConnections(); await new Promise(resolve=>server.close(resolve)); }
});

test('skill helper discovers and submits to the actual daemon', { skip: !process.env.AGENT_BUDDY_TEST_DAEMON, timeout: 12000 }, async () => {
  const {spawn} = await import('node:child_process');
  const {createInterface} = await import('node:readline');
  const child = spawn(process.env.AGENT_BUDDY_TEST_DAEMON, ['--stdio','--http','127.0.0.1:0'],
    {stdio:['pipe','ignore','pipe'],windowsHide:true});
  const closed = once(child, 'close');
  const lines = createInterface({input:child.stderr});
  try {
    const [line] = await once(lines, 'line', {signal:AbortSignal.timeout(5000)});
    const base = line.match(/listening on (http:\/\/127\.0\.0\.1:\d+)$/)?.[1];
    assert.ok(base);
    const report = await connectReporter({AGENT_BUDDY_HTTP_URL:base});
    assert.equal(await report({type:'action',agent_id:'exporter',source:'cli',kind:'command',label:'Verify fixture'}),true);
    assert.equal(await report({type:'progress',agent_id:'exporter',task_id:'fixture',completed:1,total:1,status:'succeeded'}),true);
    const snapshot = await (await fetch(base+'/v1/snapshot', {redirect:'error',signal:AbortSignal.timeout(1500)})).json();
    assert.equal(snapshot.events_processed,2);
  } finally { lines.close(); child.stdin.end(); child.kill(); await closed; }
});
