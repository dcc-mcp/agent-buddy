'use strict';
// Build-time only. The published page is a static inventory with a progressively
// enhanced workbench. No fetch(), server, package manager or external fonts.
const fs = require('node:fs');
const path = require('node:path');
const {skinManifests} = require('./export-skin.cjs');
const html = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
// < inside a JSON string is fine; only an HTML end-tag opener is special inside
// script data. Keeping the actual vector text compact matters for offline use.
const jsonScript = v => JSON.stringify(v).replace(/<\//g, '<\\/').replace(/<!--/g, '\\u003c!--');
const assetURI = s => `data:image/svg+xml;base64,${Buffer.from(s, 'utf8').toString('base64')}`;
const source = name => fs.readFileSync(path.join(__dirname, name), 'utf8').replace(/\r\n/g, '\n');
const stateNames = {idle:'待机', look:'观察', work:'操作', happy:'喜悦', warn:'警觉'};
const stateNotes = {idle:'安静停驻：两爪收拢，轻轻呼吸，再回到原位。',look:'先转动视线，再抬起一只爪沿目标方向张望。',work:'先锁定目标，再伸爪、压下、收回。动作本身不代表操作成功。',happy:'收身起跳，张开双爪，在落地时轻轻压扁。这是表情，不是成功回读。',warn:'先察觉异常，再缩身抬爪、回望；不绘制完成标记。'};
const gateNames = {'body-slot':'角色姿态',reach:'伸手途中',contact:'按键接触',selection:'目标选择','unverified-transform':'变换待回读',rotate:'轴向旋转',graph:'连线回读成功',verified:'本次回读成功',mismatch:'本次回读不符'};
const uniq = xs => [...new Set(xs)];
function renderWorkbench(index, media, tokens) {
  const entries = index.entries, sprites = entries.filter(e => e.kind === 'sprite'), effects = entries.filter(e => e.kind === 'fx');
  const initial = entries.find(e => e.id === 'sprite.fold.model.work') || sprites[0] || entries[0];
  if (!initial || !media[initial.svg]) throw Error('Workbench needs a non-empty index and matching SVG sources');
  const cell = index.cellSize, profiles = uniq(sprites.map(e => e.profile)), roles = uniq(sprites.map(e => e.role)), fxIds = uniq(effects.map(e => e.effect));
  const meta = {states:stateNames, notes:stateNotes, gates:gateNames, profiles:{}, roles:{}, skins:{}};
  for (const e of sprites) {const key = e.profile+'/'+e.role;if (!meta.skins[key]) meta.skins[key]=skinManifests(e.profile,e.role)['cua-skin.json'];}
  for (const key of profiles) meta.profiles[key] = tokens.profiles[key]?.label || key;
  for (const key of roles) {const r = tokens.roles[key]; meta.roles[key] = {label:r.label,shape:r.shapeLabel,english:r.labelEn,primary:r.primary,secondary:r.bevel,shell:r.shell};}
  const option = (value, name, selected=false) => `<option value="${html(value)}"${selected?' selected':''}>${html(name)}</option>`;
  const effectName = key => effects.find(e => e.effect === key).label.replace(/\s*·\s*\d+\s*\/\s*\d+\s*$/,'');
  const title = e => e.kind === 'fx' ? effectName(e.effect) : (e.profile === 'fold' ? meta.roles[e.role].shape : meta.roles[e.role].label);
  const row = e => {
    const sub = e.kind === 'sprite' ? `${meta.profiles[e.profile]} / ${stateNames[e.state]}` : `独立帧 ${e.frame+1} / ${effects.filter(x => x.effect === e.effect).length}`;
    const values = {profile:e.profile,role:e.role,state:e.state,effect:e.effect,frame:e.frame,frames:e.frames,gate:e.gate,strip:e.strip,anchor:e.anchor.join(',')};
    return `<li><a class="asset-row" id="entry-${html(e.id)}" href="${html(e.svg)}" data-asset-id="${html(e.id)}" data-kind="${html(e.kind)}" ${Object.entries(values).filter(([,v])=>v!=null).map(([k,v])=>`data-${k}="${html(v)}"`).join(' ')}><span class="thumb" aria-hidden="true"><span>${html(e.kind === 'fx'?'FX':e.role.slice(0,2).toUpperCase())}</span></span><span class="row-info"><strong>${html(title(e))}</strong><small>${html(sub)}</small></span><span class="row-arrow" aria-hidden="true">↗</span></a></li>`;
  };
  const startShot = assetURI(media[initial.svg]);
  const options = (all, keys, label, selected) => option('',all) + keys.map(k => option(k,label(k),k===selected)).join('');
  const sz = [24,cell,cell*2];
  const totalFrames = entries.reduce((s,e)=>s+e.frames,0);
  return `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Voxy 精灵工作台</title><meta name="description" content="Agent Buddy 的离线精灵资产库。逐帧检查角色动作与特效，导出透明 SVG、PNG 或五状态皮肤。"><link rel="alternate" type="application/json" href="index.v1.json" title="Voxy Agent 资产索引"><style>${source('workbench.css')}</style></head>
<body><a href="#inspector" class="skip">跳到所选资产</a><main class="desk" id="desk" data-initial="${html(initial.id)}">
<header class="mast"><div class="brand"><span class="brand-mark" aria-hidden="true"></span><strong>AGENT BUDDY</strong><i>/</i><span>角色设计室</span></div><div class="mast-tools"><span class="edition">FAMILY ${html(index.familyVersion)}</span><a id="open-agent" href="#agent-index">Agent 索引 <b aria-hidden="true">↘</b></a></div></header>
<section class="intro" aria-labelledby="page-title"><div><p class="imprint">VOXY <span>/</span> SPRITE LIBRARY</p><h1 id="page-title">精灵工作台<span class="title-dot" aria-hidden="true">.</span></h1><p class="intro-note">挑一个角色，翻看动作与特效，把需要的透明素材带回工位。</p></div><dl class="inventory" aria-label="馆藏统计"><div><dt>外观</dt><dd>${String(profiles.length).padStart(2,'0')}</dd></div><div><dt>工种</dt><dd>${String(roles.length).padStart(2,'0')}</dd></div><div><dt>特效</dt><dd>${String(fxIds.length).padStart(2,'0')}</dd></div></dl></section>
<noscript><p class="static-note">这是静态目录。点击每个条目可打开仓库中的透明 SVG；开启 JavaScript 后可筛选、逐帧预览并导出。</p></noscript>
<div class="mobile-bar enhance"><button id="catalog-toggle" aria-expanded="false" aria-controls="catalog">选择资产 <span aria-hidden="true">⌄</span></button><span>离线资产库</span></div>
<div class="bench"><aside class="catalog" id="catalog" aria-labelledby="catalog-heading"><div class="section-label"><h2 id="catalog-heading">资产目录</h2><span>CATALOG</span></div>
<div class="enhance filters"><div class="kind-switch" role="group" aria-label="资产类型"><button type="button" id="kind-sprite" data-kind-filter="sprite" aria-pressed="true">角色 <small>${sprites.length}</small></button><button type="button" id="kind-fx" data-kind-filter="fx" aria-pressed="false">特效 <small>${effects.length}</small></button></div>
<div id="sprite-filters" class="filter-fields"><label class="wide">外观<select id="filter-profile">${options('全部外观', profiles, k=>meta.profiles[k],initial.profile)}</select></label><label>工种<select id="filter-role">${options('全部工种', roles,k=>meta.roles[k].label)}</select></label><label>状态<select id="filter-state">${options('全部状态',index.states,k=>stateNames[k]||k,initial.state)}</select></label></div>
<div id="fx-filters" class="filter-fields" hidden><label class="wide">特效类型<select id="filter-effect">${options('全部特效',fxIds,effectName)}</select></label></div></div>
<div class="list-cap"><span id="result-count" role="status">${entries.length} 项资产</span><button class="text-button enhance" id="reset-filters">清除筛选</button></div>
<ul id="asset-list" aria-label="可选资产">${entries.map(row).join('\n')}</ul><p id="empty-list" hidden>没有匹配的资产。请清除筛选再试。</p></aside>
<section id="inspector" class="inspector" aria-labelledby="selected-title" tabindex="-1"><div class="detail-head"><div><div class="plate-number"><span class="index-tab"></span><span id="selected-series">${html(meta.profiles[initial.profile] || '独立特效')}</span><span class="slash">/</span><span id="selected-role">${html(meta.roles[initial.role]?.label || 'FX')}</span></div><h2 id="selected-title">${html(title(initial))}</h2></div><div class="asset-sign"><span class="state-dot"></span><span id="selected-state">${html(stateNames[initial.state]||'独立帧')}</span></div></div>
<div class="detail-body"><div class="viewer"><div class="stage" id="stage" data-background="charcoal" data-scale-px="${cell*2}"><div class="stage-cap"><span>透明底片</span><span id="stage-resolution">${cell} × ${cell}</span></div><div class="register" aria-hidden="true"><i></i><i></i><i></i><i></i></div><div id="hero-window" class="hero-window" style="--cel-size:${cell*2}px"><img id="hero-img" alt="${html(initial.label)}" width="${cell*2}" height="${cell*2}" src="${startShot}"></div><div class="stage-foot"><code id="stage-number">F.01</code><span>RGBA</span></div></div>
<div class="proof-controls enhance"><div role="group" aria-label="预览底色"><span class="group-label">底色</span>${[['charcoal','炭灰'],['cream','奶油'],['checker','棋盘格']].map(([k,n],i)=>`<button class="ground" data-ground="${k}" title="${n}底" aria-label="${n}底" aria-pressed="${!i}"><span></span></button>`).join('')}</div><div role="group" aria-label="预览像素尺寸"><span class="group-label">像素</span>${sz.map((n,i)=>`<button class="zoom" data-scale="${n}" aria-label="${n} 像素" aria-pressed="${i===2}">${n}</button>`).join('')}</div></div>
<div class="film-head enhance"><div class="film-title"><h3>逐帧检查</h3><code id="frame-count">01 / ${String(initial.frames).padStart(2,'0')}</code></div><div class="transport" role="group" aria-label="帧播放控制"><button id="frame-prev" aria-label="上一帧" title="上一帧">‹</button><button id="frame-play" aria-label="播放预览" title="播放预览" aria-pressed="false"><i class="play-glyph" aria-hidden="true"></i></button><button id="frame-next" aria-label="下一帧" title="下一帧">›</button></div></div><div id="filmstrip" class="enhance" role="group" aria-label="选择帧"></div><p id="motion-note" class="motion-note" hidden>已开启减少动态效果；可手动逐帧检查。</p></div>
<aside class="spec" aria-label="当前资产资料"><div class="spec-head"><span class="tag-rule"></span><h3>底片说明</h3></div><p id="selected-desc">${html(initial.description || stateNotes[initial.state] || '')}</p><dl class="spec-list"><div><dt>底片</dt><dd id="source-size">${cell} × ${cell} px</dd></div><div><dt>锚点</dt><dd id="source-anchor">${html(initial.anchor.join(' / '))}</dd></div><div><dt>触发条件</dt><dd id="source-gate">${html(gateNames[initial.gate]||initial.gate)}</dd></div></dl>
<div class="export-tools enhance"><h3>导出资产</h3><div class="export-grid"><button id="export-png" class="primary" data-export="png"><span aria-hidden="true">↓</span> 当前帧 PNG</button><button id="export-svg" data-export="svg">SVG</button><button id="export-strip" data-export="strip">帧条 PNG</button><button id="export-skin" data-export="skin">五态皮肤 JSON</button></div><p id="export-help">底色不写入文件。五态皮肤使用同一外观与工种的五张标准首帧。</p></div>
<div class="id-block"><span>ASSET ID</span><code id="selected-id">${html(initial.id)}</code></div></aside></div></section></div>
<details class="agent" id="agent-index"><summary><span>Agent 索引 <small>机器可读</small></span><span class="disclose" aria-hidden="true">＋</span></summary><div class="agent-content"><div><h3>当前条目</h3><p>路径以仓库中的工作台目录为基准。独立页面已嵌入画稿；要取文件，请使用导出按钮。</p><pre id="entry-snippet" tabindex="0">${html(JSON.stringify(initial,null,2))}</pre><button class="enhance" id="copy-entry">复制条目 JSON</button></div><div><h3>完整目录</h3><p>按稳定 ID 定位角色或特效；帧编号从 0 开始，横向帧条从左往右读。工作台播放不代表宿主已执行或验证操作。</p><p><code>${html(index.schema)}</code><br>${entries.length} 个条目 · ${totalFrames} 帧</p><button class="enhance" id="export-index" data-export="index">导出完整索引 JSON ↓</button><noscript><p><a href="index.v1.json">打开仓库索引 JSON</a></p></noscript></div></div></details>
<footer><span>AGENT BUDDY <i>/</i> VOXY</span><span>SPRITE LIBRARY &nbsp;·&nbsp; v${html(index.version)}</span></footer><p id="notice" role="status" aria-live="polite"></p></main>
<script type="application/json" id="voxy-asset-index">${jsonScript(index)}</script><script type="application/json" id="voxy-asset-media">${jsonScript(media)}</script><script type="application/json" id="voxy-workbench-meta">${jsonScript(meta)}</script><script>${source('workbench-client.js')}</script>
</body></html>\n`;
}
module.exports = {renderWorkbench};
