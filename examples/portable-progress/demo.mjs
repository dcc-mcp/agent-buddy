import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { fixture, plainCopy } from './copy.mjs';
import { mcpCopy } from './mcp-copy.mjs';
import { observeDaemon } from './observe.mjs';

export async function runDemo({ daemon, scratch = process.env.PORTABLE_PROGRESS_SCRATCH || tmpdir() } = {}) {
  const root = await mkdtemp(join(scratch, 'portable-progress-'));
  try {
    const source = join(root, 'source.txt');
    await writeFile(source, fixture(), { flag: 'wx' });
    const work = async emit => {
      const plain = await plainCopy(emit, source, join(root, 'plain-copy.txt'));
      const mcp = await mcpCopy(emit, root);
      assert.equal(plain.sha256, mcp.sha256);
      return { plain, mcp };
    };
    // No default endpoint: never connect to an unrelated running service.
    const disabled = ['AGENT_BODY_DISABLE', 'AGENT_BUDDY_DISABLE', 'DCC_BUDDY_DISABLE']
      .map(name => process.env[name]?.trim()).find(Boolean);
    if (!daemon || /^(1|yes|true|on)$/i.test(disabled)) {
      return { mode: 'headless', ...(await work(() => {})) };
    }
    return await observeDaemon(daemon, work);
  } finally { await rm(root, { recursive: true, force: true }); }
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  const [flag, exe, ...extra] = process.argv.slice(2);
  if (extra.length || (flag !== undefined && (flag !== '--daemon' || !exe))) {
    throw new Error('Usage: node demo.mjs [--daemon <path-to-agent-body-daemon>]');
  }
  console.log(JSON.stringify(await runDemo({ daemon: exe && resolve(exe) }), null, 2));
}
