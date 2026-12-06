'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { spawnSync } = require('node:child_process');
const { compileFunction } = require('node:vm');

const root = path.resolve(__dirname, '../..');

function checkMarkdownLinks(mdRel) {
  const full = path.join(root, mdRel);
  const dir = path.dirname(full);
  const text = fs.readFileSync(full, 'utf8');
  for (const [, url] of text.matchAll(/\[[^\]]*\]\(([^)\s]+)\)/g)) {
    if (/^[a-z]+:/i.test(url) || url.startsWith('#')) continue;
    const [file, anchor] = url.split('#');
    const target = path.resolve(dir, file);
    assert.ok(fs.existsSync(target), `${mdRel}: broken link ${url}`);
    if (anchor && target.endsWith('.html')) {
      assert.ok(fs.readFileSync(target, 'utf8').includes(`id="${anchor}"`), `${mdRel}: missing anchor #${anchor}`);
    }
  }
}

test('Root README, Portability guide, and Skills docs have valid local links and clean frontmatter', () => {
  for (const rel of ['README.md', 'docs/PORTABILITY.md', 'skills/README.md']) {
    checkMarkdownLinks(rel);
  }
  for (const skill of ['voxy-asset-kit', 'voxy-behavior-port']) {
    const md = fs.readFileSync(path.join(root, 'skills', skill, 'SKILL.md'), 'utf8');
    const lines = md.split(/\r?\n/);
    assert.ok(lines.length <= 100, `${skill}/SKILL.md should stay concise (<= 100 lines, got ${lines.length})`);
    const fm = md.match(/^---\r?\n([\s\S]*?)\r?\n---/);
    assert.ok(fm, `${skill}/SKILL.md missing YAML frontmatter`);
    assert.match(fm[1], new RegExp(`^name:\\s*${skill}\\s*$`, 'm'));
    assert.match(fm[1], /^description:\s*.+Use when\b/m);
  }
});

test('Standalone HTML/CSS atlas viewer references existing 4x5 atlas and compiles inline script', () => {
  const htmlPath = path.join(root, 'examples/portable/atlas-viewer.html');
  const html = fs.readFileSync(htmlPath, 'utf8');
  const atlasRel = '../../docs/design/sprites/examples/fold-model/atlas.png';
  assert.ok(html.includes(atlasRel), 'atlas-viewer must reference relative fold-model atlas.png');
  assert.ok(fs.existsSync(path.resolve(path.dirname(htmlPath), atlasRel)));
  assert.ok(html.includes('review') && html.includes('flip_with_gaze=false'));
  const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];
  compileFunction(script);
});

test('Python stdlib asset CLI works when Python 3 is installed (or skips cleanly if absent)', (t) => {
  const py = ['python3', 'python', 'py'].find(cmd => {
    const r = spawnSync(cmd, ['--version'], { encoding: 'utf8', windowsHide: true });
    return !r.error && r.status === 0 && /Python 3\./.test((r.stdout || '') + (r.stderr || ''));
  });
  const script = path.join(root, 'examples/portable/voxy_assets.py');
  assert.ok(fs.existsSync(script));
  if (!py) {
    t.skip('Python 3 is not installed on PATH in this environment');
    return;
  }
  const help = spawnSync(py, [script, '--help'], { encoding: 'utf8', windowsHide: true });
  assert.equal(help.status, 0);
  const listed = spawnSync(py, [script, '--root', root, 'list', '--profile', 'fold', '--role', 'model', '--state', 'work'], { encoding: 'utf8', windowsHide: true });
  assert.equal(listed.status, 0, listed.stderr);
  const rows = JSON.parse(listed.stdout);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].id, 'sprite.fold.model.work');

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'voxy-py-'));
  try {
    const outSvg = path.join(tmp, 'copied.svg');
    const cp = spawnSync(py, [script, '--root', root, 'copy', 'sprite.fold.model.work', '--out', outSvg], { encoding: 'utf8', windowsHide: true });
    assert.equal(cp.status, 0, cp.stderr);
    assert.ok(fs.readFileSync(outSvg, 'utf8').includes('<svg'));
    // Must refuse overwrite
    const again = spawnSync(py, [script, '--root', root, 'copy', 'sprite.fold.model.work', '--out', outSvg], { encoding: 'utf8', windowsHide: true });
    assert.notEqual(again.status, 0);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
