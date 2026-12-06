/* Inlined by workbench.cjs. Content and export sources are embedded, not fetched. */
(() => {
  'use strict';
  const $ = id => document.getElementById(id), all = selector => [...document.querySelectorAll(selector)];
  const index = JSON.parse($('voxy-asset-index').textContent), media = JSON.parse($('voxy-asset-media').textContent), meta = JSON.parse($('voxy-workbench-meta').textContent);
  const entries = index.entries, size = index.cellSize, byId = new Map(entries.map(e=>[e.id,e]));
  const rows = new Map(all('#asset-list [data-asset-id]').map(a=>[a.dataset.assetId,a]));
  const effectGroups = new Map();
  for (const e of entries) if (e.kind==='fx') {if (!effectGroups.has(e.effect)) effectGroups.set(e.effect,[]); effectGroups.get(e.effect).push(e);}
  for (const group of effectGroups.values()) group.sort((a,b)=>a.frame-b.frame);
  const motion = window.matchMedia('(prefers-reduced-motion: reduce)'), narrow = window.matchMedia('(max-width: 650px)');
  const stage = $('stage'), note = $('notice'), buttons = all('[data-export]');
  let current = byId.get($('desk').dataset.initial), frame = 0, kind = current.kind, playClock = null, messageClock = null, allowExport = true, busy = false;
  const stripCache = new Map(), imageCache = new Map();
  const padded = n => String(n).padStart(2,'0');
  const setText = (id,text) => {$(id).textContent=text;};
  const pressed = (el,on) => el.setAttribute('aria-pressed',String(on));
  function status(text) {clearTimeout(messageClock); note.textContent=text; messageClock=setTimeout(()=>{note.textContent='';},5500);}
  function svgUrl(key,svg) {if (!imageCache.has(key)) imageCache.set(key,'data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg));return imageCache.get(key);}
  const sourceUrl = path => svgUrl(path,media[path]);
  function fxName(e) {return e.label.replace(/\s*·\s*\d+\s*\/\s*\d+\s*$/,'');}
  function getFrames(e) {return e.kind==='sprite'?e.frames:effectGroups.get(e.effect).length;}
  function frameSVG(e,f) {
    if (e.kind==='fx') return media[effectGroups.get(e.effect)[f].svg];
    if (!f) return media[e.svg];
    // The exporter and filmstrip share this crop. Keep only the selected group,
    // preserving root paint attributes and any local defs; no linked SVG/image.
    if (!stripCache.has(e.id)) {
      const root = new DOMParser().parseFromString(media[e.strip],'image/svg+xml').documentElement;
      const cels = [...root.children].filter(el=>el.hasAttribute('data-frame'));
      if(cels.length!==e.frames) throw Error('帧条结构与索引不一致：'+e.id);
      const vb = root.getAttribute('viewBox').trim().split(/[\s,]+/).map(Number), w = vb[2]/e.frames;
      const serialized = cels.map((cel,i)=>{
        if (i===0) return media[e.svg];
        const svg = root.cloneNode(false);
        svg.setAttribute('width',String(size));svg.setAttribute('height',String(size));
        svg.setAttribute('viewBox',[vb[0],vb[1],w,vb[3]].join(' '));
        const title = root.ownerDocument.createElementNS(root.namespaceURI,'title');title.textContent=e.id+' / frame '+i;svg.appendChild(title);
        for(const child of root.children) if(child.localName==='defs'||child.localName==='style') svg.appendChild(child.cloneNode(true));
        const offset=root.ownerDocument.createElementNS(root.namespaceURI,'g');offset.setAttribute('transform','translate('+(-i*w)+' 0)');
        offset.appendChild(cel.cloneNode(true));svg.appendChild(offset);return new XMLSerializer().serializeToString(svg)+'\n';
      });stripCache.set(e.id,serialized);
    }
    return stripCache.get(e.id)[f];
  }
  const frameUrl = (e,f) => e.kind==='fx'?sourceUrl(effectGroups.get(e.effect)[f].svg):(!f?sourceUrl(e.svg):svgUrl(e.id+'@'+f,frameSVG(e,f)));
  function addThumb(a,e) {const thumb = a.querySelector('.thumb');if(thumb.querySelector('img')) return;
    const img=document.createElement('img');img.src=sourceUrl(e.svg);img.alt='';img.decoding='async';thumb.replaceChildren(img);}
  function listRowState(previous) {
    if (previous) rows.get(previous.id)?.removeAttribute('aria-current');
    rows.get(current.id)?.setAttribute('aria-current','true');
  }
  function playbackControls() {
    const playing = playClock!==null, label = playing?'暂停预览':'播放预览', single = !current || getFrames(current)<2;
    pressed($('frame-play'),playing);$('frame-play').setAttribute('aria-label',label);$('frame-play').title=label;
    $('frame-play').disabled=motion.matches || single;$('frame-prev').disabled=$('frame-next').disabled=single;$('motion-note').hidden=!motion.matches;
  }
  function stop() {if(playClock!==null) clearInterval(playClock);playClock=null;playbackControls();}
  function updateDetails() {
    const e=current,isFx=e.kind==='fx',role=meta.roles[e.role];
    setText('selected-title',isFx?fxName(e):(e.profile==='fold'?role.shape:role.label));
    setText('selected-series',isFx?'独立特效':meta.profiles[e.profile]);setText('selected-role',isFx?'FX':role.label);
    setText('selected-state',isFx?'独立帧':meta.states[e.state]||e.state);
    setText('selected-desc',isFx?(e.description||'独立透明特效，可叠加到角色动作上。'):meta.notes[e.state]);
    setText('source-size',size+' × '+size+' px');setText('source-anchor',e.anchor.join(' / '));setText('source-gate',meta.gates[e.gate]||e.gate);
    setText('selected-id',e.id);setText('entry-snippet',JSON.stringify(e,null,2));
    $('export-strip').hidden=isFx;$('export-skin').hidden=isFx;
    $('export-png').parentElement.classList.toggle('fx',isFx);
    setText('export-help',!allowExport?'当前共享视图不提供下载；仍可查看、复制索引。在本地打开工作台可导出。':isFx?'仅导出当前特效帧，按主控色预览。触发条件由宿主判断，不随图片执行。':'预览底色不写入文件。五态皮肤使用这一角色的五张标准首帧。');
    for(const b of buttons) b.disabled=busy||!allowExport;
    buttons.forEach(b=>{if(b.dataset.export!=='strip'&&b.dataset.export!=='skin')b.hidden=!allowExport;else b.hidden=!allowExport||isFx;});
  }
  function reel() {
    const reel=$('filmstrip'), frag=document.createDocumentFragment(), total=getFrames(current);
    for(let i=0;i<total;i++) {
      const b=document.createElement('button'),img=document.createElement('img'),label=document.createElement('span');
      b.type='button';b.className='film-cell';b.dataset.frame=String(i);b.setAttribute('aria-label','第 '+(i+1)+' 帧');
      img.src=frameUrl(current,i);img.alt='';img.decoding='async';label.textContent=padded(i+1);b.append(img,label);frag.appendChild(b);
    }
    reel.style.setProperty('--exposures',String(total));reel.replaceChildren(frag);
  }
  function drawFrame() {
    $('hero-img').src=frameUrl(current,frame);$('hero-img').alt=current.label+'，第 '+(frame+1)+' 帧';
    $('hero-window').dataset.frame=String(frame);stage.dataset.asset=current.id;stage.dataset.frame=String(frame);
    setText('stage-number','F.'+padded(frame+1));setText('frame-count',padded(frame+1)+' / '+padded(getFrames(current)));
    for (const el of $('filmstrip').children) pressed(el,Number(el.dataset.frame)===frame);
  }
  function seek(f) {
    const count = getFrames(current);frame=(f%count+count)%count;
    if (current.kind==='fx') {const next = effectGroups.get(current.effect)[frame];if (next!==current) {const previous=current;current=next;listRowState(previous);updateDetails();}}
    drawFrame();
  }
  function choose(e) {
    stop();const previous=current;current=e;kind=e.kind;frame=e.kind==='fx'?effectGroups.get(e.effect).indexOf(e):0;
    listRowState(previous);$('inspector').hidden=false;updateDetails();reel();drawFrame();playbackControls();
  }
  function applyFilters(preferred) {
    stop();const f = Object.fromEntries(['profile','role','state','effect'].map(k=>[k,$('filter-'+k).value]));
    const shown=[];
    for(const e of entries) {
      const keys=kind==='sprite'?['profile','role','state']:['effect'];const match = e.kind===kind && keys.every(k=>!f[k]||e[k]===f[k]);
      const a=rows.get(e.id);a.parentElement.hidden=!match;
      if(match) {shown.push(e);addThumb(a,e);}
    }
    const frameTotal = shown.reduce((sum,e)=>sum+e.frames,0);
    setText('result-count',shown.length+(kind==='sprite'?' 组 · '+frameTotal+' 帧':' 张特效帧'));
    $('empty-list').hidden=shown.length!==0;pressed($('kind-sprite'),kind==='sprite');pressed($('kind-fx'),kind==='fx');
    $('sprite-filters').hidden=kind!=='sprite';$('fx-filters').hidden=kind!=='fx';
    if(shown.length){
      const score=e=>current.kind===e.kind&&e.kind==='sprite'?4*(e.role===current.role)+2*(e.state===current.state)+(e.profile===current.profile):0;
      const best=shown.includes(preferred)?preferred:shown.includes(current)?current:shown.reduce((a,b)=>score(b)>score(a)?b:a);
      choose(best);
      const list=$('asset-list'),row=rows.get(best.id),r=row.getBoundingClientRect(),l=list.getBoundingClientRect();
      if(r.top<l.top || r.bottom>l.bottom)list.scrollTop+=r.top-l.top;
    }else $('inspector').hidden=true;
  }
  function mobileCatalog(open) {$('catalog').classList.toggle('expanded',open);$('catalog-toggle').setAttribute('aria-expanded',String(open));}
  function previewScale(n) {
    $('hero-window').style.setProperty('--cel-size',n+'px');stage.dataset.scalePx=String(n);
    all('[data-scale]').forEach(b=>pressed(b,Number(b.dataset.scale)===n));
  }
  function pngCanvas(svg,w,h) {
    return new Promise((resolve,reject)=>{
      const img=new Image();img.onload=()=>{try {
        const c=document.createElement('canvas');c.width=w;c.height=h;const ctx=c.getContext('2d',{alpha:true});
        if(!ctx) throw Error('浏览器未启用透明画布');ctx.clearRect(0,0,w,h);ctx.drawImage(img,0,0,w,h);resolve(c);
      }catch(err){reject(err);}}; img.onerror=()=>reject(Error('无法读取内嵌底片'));img.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg);
    });
  }
  const canvasBlob = c => new Promise((resolve,reject)=>c.toBlob(b=>b?resolve(b):reject(Error('无法编码透明 PNG')),'image/png'));
  async function packSkin(e) {
    const template=meta.skins[e.profile+'/'+e.role], base={...template,sprites:{...template.sprites}};
    for(const s of index.states){const slot=byId.get('sprite.'+[e.profile,e.role,s].join('.'));if(!slot) throw Error('缺少 '+s+' 状态');
      base.sprites[s]=(await pngCanvas(media[slot.svg],size,size)).toDataURL('image/png');
      if(!base.sprites[s].startsWith('data:image/png;base64,') || base.sprites[s].length>256*1024) throw Error(s+' 槽超出皮肤 PNG 限制');}
    return JSON.stringify(base,null,2)+'\n';
  }
  // Never initiate a save on load. A viewer declining Magpie's confirmation is
  // final: do not downgrade to another download route in the same environment.
  const hasHost = () => typeof window.claude?.use==='function';
  async function save(filename,data,mime) {
    if(hasHost()) {
      const api=await window.claude.use('downloads');
      if(!api) {allowExport=false;updateDetails();throw Object.assign(Error('此视图无法下载，请在本地工作台导出。'),{code:'unavailable'});}
      await api.save({filename,data});return '已保存：'+filename;
    }
    const blob=data instanceof Blob?data:new Blob([data],{type:mime});
    const url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download=filename;a.hidden=true;
    document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),15000);return '已发起下载：'+filename;
  }
  async function exportAsset(action) {
    if(busy||!allowExport) return;const e=current,f=frame;
    if(e.kind==='fx' && ['strip','skin'].includes(action))return;
    stop();busy=true;updateDetails();
    try {
      let filename,data,mime;
      const stem=e.id+(e.kind==='sprite'?'.f'+f:'');
      if(action==='index'){filename='index.v1.json';data=JSON.stringify(index,null,2)+'\n';mime='application/json';}
      else if(action==='skin'){filename='voxy.'+e.profile+'.'+e.role+'.skin.json';data=await packSkin(e);mime='application/json';}
      else if(action==='strip'){filename=e.id+'.strip.png';data=await canvasBlob(await pngCanvas(media[e.strip],size*e.frames,size));mime='image/png';}
      else if(action==='svg'){filename=stem+'.svg';data=frameSVG(e,f);mime='image/svg+xml';}
      else if(action==='png'){filename=stem+'.png';data=await canvasBlob(await pngCanvas(frameSVG(e,f),size,size));mime='image/png';}
      else throw Error('未知导出格式');
      status(await save(filename,data,mime));
    }catch(err){const messages={declined:'已取消保存。',rate_limited:'另一个文件正在等待确认，请稍后再试。',unavailable:'此视图无法下载，请打开本地工作台导出。'};status(messages[err.code]||'导出失败：'+err.message);}
    finally{busy=false;updateDetails();}
  }
  $('asset-list').addEventListener('click',ev=>{const a=ev.target.closest('a[data-asset-id]');if(!a)return;ev.preventDefault();choose(byId.get(a.dataset.assetId));
    if(narrow.matches){mobileCatalog(false);$('inspector').focus();}});
  $('catalog-toggle').addEventListener('click',()=>mobileCatalog($('catalog-toggle').getAttribute('aria-expanded')!=='true'));
  for(const k of ['sprite','fx']) $('kind-'+k).addEventListener('click',()=>{kind=k;applyFilters();});
  for(const k of ['profile','role','state','effect']) $('filter-'+k).addEventListener('change',()=>applyFilters());
  $('reset-filters').addEventListener('click',()=>{for(const k of ['profile','role','state','effect'])$('filter-'+k).value='';applyFilters();});
  $('filmstrip').addEventListener('click',ev=>{const btn=ev.target.closest('button[data-frame]');if(btn){stop();seek(Number(btn.dataset.frame));}});
  $('frame-prev').addEventListener('click',()=>{stop();seek(frame-1);});$('frame-next').addEventListener('click',()=>{stop();seek(frame+1);});
  $('frame-play').addEventListener('click',()=>{if(playClock!==null)stop();else if(!motion.matches && getFrames(current)>1){playClock=setInterval(()=>seek(frame+1),250);playbackControls();}});
  if(motion.addEventListener)motion.addEventListener('change',()=>stop());else if(motion.addListener)motion.addListener(()=>stop());
  document.addEventListener('visibilitychange',()=>{if(document.hidden)stop();});
  window.addEventListener('pagehide',stop);
  all('[data-ground]').forEach(b=>b.addEventListener('click',()=>{stage.dataset.background=b.dataset.ground;all('[data-ground]').forEach(x=>pressed(x,x===b));}));
  all('[data-scale]').forEach(b=>b.addEventListener('click',()=>previewScale(Number(b.dataset.scale))));
  buttons.forEach(b=>b.addEventListener('click',()=>exportAsset(b.dataset.export)));
  $('open-agent').addEventListener('click',()=>{$('agent-index').open=true;});
  $('copy-entry').addEventListener('click',async()=>{const el=$('entry-snippet');
    try{if(!navigator.clipboard?.writeText)throw Error();await navigator.clipboard.writeText(el.textContent);status('已复制当前条目 JSON。');}
    catch{const selection=window.getSelection();el.focus();if(selection){const range=document.createRange();range.selectNodeContents(el);selection.removeAllRanges();selection.addRange(range);}status('复制权限不可用。条目已选中，请用系统复制命令。');}});
  document.body.classList.add('ready');applyFilters(current);
  if(hasHost()) window.claude.use('downloads').then(api=>{if(!api){allowExport=false;updateDetails();}}).catch(()=>{allowExport=false;updateDetails();});
})();
