import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { open, readFile, stat } from 'node:fs/promises';

export const CHUNK = 65_536;
export const fixture = () => Buffer.from('0123456789abcdef'.repeat(12_500));
export const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

// The caller owns the count. V2 status.progress is a fraction, not a byte
// counter: keep the exact count and unit in sanitized, application-owned detail.
export async function tracked(emit, session, total, unit, operation) {
  let completed = 0;
  const report = status => emit({
    type: 'status', session, status, detail: `${completed}/${total} ${unit}`,
    // Empty work has no meaningful running fraction. It is complete only once verified.
    ...(total > 0 ? { progress: completed / total } : status === 'done' ? { progress: 1 } : {}),
  });
  emit({ type: 'session_start', session, label: session, role: 'code' });
  report('busy');
  try {
    const result = await operation(delta => { completed += delta; report('busy'); });
    assert.equal(completed, total, 'operation did not complete its declared units');
    report('done');
    return result;
  } catch (error) {
    report('failed'); // last measured count, without publishing the error or any path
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

export async function plainCopy(emit, source, destination) {
  const { size } = await stat(source);
  return tracked(emit, 'plain-copy', size, 'bytes', async advance => {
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
