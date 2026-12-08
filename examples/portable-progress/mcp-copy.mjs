import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Client } from '@modelcontextprotocol/client';
import { StdioClientTransport } from '@modelcontextprotocol/client/stdio';
import { tracked, verifyCopy } from './copy.mjs';

const serverBin = join(dirname(fileURLToPath(import.meta.resolve('@modelcontextprotocol/server-filesystem/package.json'))), 'dist', 'index.js');
const tools = ['read_text_file', 'write_file', 'get_file_info'];

// The stock server knows nothing about Agent Buddy. Instrument the *caller's* existing
// tool loop. Compare only bounded counts and approved tool names, not arguments.
export async function mcpCopy(emit, root) {
  const source = join(root, 'source.txt');
  const destination = join(root, 'mcp-copy.txt');
  const client = new Client({ name: 'portable-progress', version: '1.0.0' }, {
    versionNegotiation: { mode: { pin: '2026-07-28' } },
  });
  const transport = new StdioClientTransport({
    command: process.execPath, args: [serverBin, '--confine-roots', root], cwd: root,
    stderr: 'ignore', // server startup logs include the private temp directory
  });
  return tracked(emit, 'mcp-copy', tools.length, 'calls', async advance => {
    const timeline = [];
    try {
      await client.connect(transport, { timeout: 10_000 });
      assert.equal(client.getProtocolEra(), 'modern');
      timeline.push({ method: 'server/discover', protocol: client.getNegotiatedProtocolVersion(), server: client.getServerVersion()?.name });
      const catalog = await client.listTools({}, { timeout: 10_000 });
      for (const name of tools) assert.ok(catalog.tools.some(tool => tool.name === name), `missing tool ${name}`);
      timeline.push({ method: 'tools/list', found: catalog.tools.length });
      async function call(name, args) {
        const result = await client.callTool({ name, arguments: args }, { timeout: 10_000 });
        assert.ok(!result.isError, `${name} returned a tool error`);
        const text = result.structuredContent?.content;
        assert.equal(typeof text, 'string', `${name} returned no text`);
        timeline.push({ method: 'tools/call', tool: name });
        emit({ type: 'orav', session: 'mcp-copy', phase: 'act', ok: true, detail: name });
        advance(1);
        return text;
      }
      const content = await call('read_text_file', { path: source });
      await call('write_file', { path: destination, content });
      const info = await call('get_file_info', { path: destination });
      const measured = await verifyCopy(source, destination);
      assert.match(info, new RegExp(`^size: ${measured.bytes}$`, 'm'));
      return { ...measured, timeline };
    } finally { await client.close(); }
  });
}
