'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const base = path.resolve(__dirname, '..');
const book = fs.readFileSync(path.join(base, 'voxy-foldbook.html'), 'utf8');
const plates = [...book.matchAll(/<article class="plate" id="([^"]+)"[\s\S]*?<\/article>/g)];
const ids = ['origin','desk','split','shape','craft','perch'];

test('Six distinct plates link to full-size, correctly sized local WebPs and have accessible descriptions', () => {
  assert.deepEqual(plates.map(p => p[1]), ids);
  const files = new Set();
  for (const [node, id] of plates) {
    const [, src, w, h] = node.match(/<img src="([^"]+)" width="(\d+)" height="(\d+)"/);
    assert.match(node, /alt="[^"\n]{10,}"/u);
    assert.ok(node.includes(`href="${src}"`));
    assert.ok(book.includes(`href="#${id}"`));
    const b = fs.readFileSync(path.join(base, src));
    assert.equal(b.toString('ascii', 0, 4), 'RIFF');assert.equal(b.toString('ascii', 8, 16), 'WEBPVP8 ');
    assert.equal(b.readUInt16LE(26)&16383, +w);assert.equal(b.readUInt16LE(28)&16383, +h);
    assert.ok(+w >= 1200 && b.length > 30000);files.add(src);
  }
  assert.equal(files.size, 6);
  for (const m of book.matchAll(/href="([^"#]+\.html)"/g)) assert.ok(fs.existsSync(path.join(base, m[1])));
});

test('Foldbook covers the seven specialist role IDs of the classic family without redefining the default', () => {
  const original = fs.readFileSync(path.join(base,'DESIGN-SPEC-voxy-family.md'), 'utf8');
  const roles = [...book.matchAll(/data-role="([^" ]+)"/g)].map(m=>m[1]);
  assert.deepEqual(roles.sort(), ['anim','code','lookdev','model','param','rig','skin']);
  for (const role of roles) assert.ok(original.includes('| `'+role+'` |'));
  assert.match(book, /不替换经典 Voxy/);
});

test('Hash navigation, page edges, keyboard focus and back navigation present exactly one plate', () => {
  function el(){const ev={}, at={};return {ev,at,focus(){this.focused=true}, addEventListener(k,fn){ev[k]=fn},setAttribute(k,v){at[k]=v},removeAttribute(k){delete at[k]},getBoundingClientRect(){return {bottom:10}},classList:{add(){}}};}
  const byId=Object.fromEntries([...ids,'prev','next','readout'].map(k=>[k,el()]));
  ids.forEach(k=>byId[k].querySelector=()=>({textContent:k}));
  const links=ids.map(id=>Object.assign(el(),{hash:'#'+id})), nav=el(), window=el();
  const location={hash:'#split'};const history={pushState(_s,_t,h){location.hash=h}};
  const document={body:el(),querySelectorAll:()=>links,getElementById:id=>byId[id],querySelector:()=>nav};
  vm.runInNewContext(book.match(/<script>([\s\S]+?)<\/script>/)[1],{document,window,history,location});
  const current=()=>ids.filter(id=>!byId[id].hidden);
  assert.deepEqual(current(),['split']);byId.next.ev.click();assert.deepEqual(current(),['shape']);
  nav.ev.keydown({key:'End',preventDefault(){}});assert.deepEqual(current(),['perch']);assert.ok(links.at(-1).focused && byId.next.disabled);
  nav.ev.keydown({key:'Home',preventDefault(){}});assert.ok(byId.prev.disabled);assert.deepEqual(current(),['origin']);
  links[4].ev.click({preventDefault(){}});assert.deepEqual(current(),['craft']);
  location.hash='#desk';window.ev.popstate();assert.deepEqual(current(),['desk']);assert.equal(links[1].at['aria-current'],'page');
  location.hash='#missing';window.ev.hashchange();assert.deepEqual(current(),['origin']);
});
