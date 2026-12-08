import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { open, readFile, stat } from 'node:fs/promises';

export const CHUNK = 65_536;
export const fixture = () => Buffer.from('0123456789abcdef'.repeat(12_500));
export const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

// The operation owns the facts. Buddy receives only ids, counts and units:
// never a file body, full path, prompt or tool argument. Emits are best effort.
export async function tracked(buddy, taskId, total, unit, operation) {
  let completed = 0;
  const report = status => buddy.emitProgress('copy-worker', taskId, completed, status, { total, unit });
  report('running');
  try {
    const result = await operation(delta => { completed += delta; report('running'); });
    assert.equal(completed, total, 'operation did not complete its declared units');
    report('succeeded');
    return result;
  } catch (error) {
    report('failed'); // actual last completed count, including on partial failure
    throw error;
  }
}

export async function verifyCopy(source, destination) {
  const [a, b] = await Promise.all([readFile(source), readFile(destination)]);
  assert.equal(b.length, a.length, 'copy size mismatch');
  const digest = sha256(b);
  assert.equal(digest, sha256(a), 'copy digest mismatch');
  return { bytes: b.length, sha256: digest };
}

export async function plainCopy(buddy, source, destination) {
  const { size } = await stat(source);
  return tracked(buddy, 'plain-copy', size, 'bytes', async advance => {
    const input = await open(source, 'r');
    try {
      const output = await open(destination, 'wx');
      try {
        const block = Buffer.alloc(CHUNK);
        for (;;) {
          const { bytesRead } = await input.read(block);
          if (!bytesRead) break;
          await output.writeFile(block.subarray(0, bytesRead));
          advance(bytesRead); // only after the entire chunk has been written
        }
      } finally { await output.close(); }
    } finally { await input.close(); }
    return verifyCopy(source, destination);
  });
}
