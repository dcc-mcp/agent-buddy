/* Voxy's window seat. Local model-book performance; no runtime/host commands. */
(() => {
  'use strict';
  const $ = id => document.getElementById(id);
  const canvas = $('soulCanvas'), acting = window.VoxyActing;
  if (!canvas || !acting) return;
  const taskButtons = [...document.querySelectorAll('#soulTasks [data-task]')];
  const actButtons = [...document.querySelectorAll('#soulActs [data-act]')];
  const periodSelect = $('soulTime'), weatherSelect = $('soulWeather'), seasonSelect = $('soulSeason');
  const moodSelect = $('soulMood');
  const outfitSelect = $('soulOutfit'), deskCheck = $('soulDesk'), form = $('soulForm'), cmd = $('soulCmd');
  const hint = $('soulCmdHint'), hintDefault = hint?.textContent || '本地关键词切换情境，不执行任务。';
  const live = $('soulLive'), stateLabel = $('soulState'), beatLabel = $('soulBeat'), lineLabel = $('soulLine'), costumeLabel = $('soulCostume');
  const NAMES = {
    task: {routine:'日常任务', work:'专注干活', consult:'休闲咨询', chat:'随便聊聊'},
    mood: {calm:'平静', bright:'雀跃', tired:'困倦', grumpy:'闹别扭'},
    period: {morning:'清晨', day:'白天', dusk:'黄昏', night:'夜晚'},
    weather: {clear:'晴', rain:'雨', snow:'雪', wind:'风'},
    season: {spring:'春', summer:'夏', autumn:'秋', winter:'冬'},
    outfit: {none:'原版素装', scarf:'针织围巾', bow:'小领结', satchel:'小挎包', pin:'花朵别针', kerchief:'水手巾', leaf:'银杏叶胸针'}
  };
  const SEASON_COSTUME = {spring:'pin', summer:'kerchief', autumn:'leaf', winter:'scarf'};
  const MANUAL_COSTUMES = ['auto','none','scarf','bow','satchel','pin','kerchief','leaf'];
  const timeNow = () => performance.now() / 1000;
  const write = (el, text) => { if (el && el.textContent !== text) el.textContent = text; };
  const still = () => prefersReducedComicMotion();
  const actor = new Voxy({hue:ROLES.lead.hue, crown:true, r:60, hands:'float'});
  const stageOpts = {reduced:false};
  // Only these two explicit preferences survive reload. The command and interactions never do.
  const prefKey = 'voxy.book.theatre.style.v1';
  try {
    const pref = JSON.parse(window.localStorage.getItem(prefKey) || '{}');
    if (MANUAL_COSTUMES.includes(pref?.outfit)) outfitSelect.value = pref.outfit;
    if (typeof pref?.sync === 'boolean') deskCheck.checked = pref.sync;
  } catch { /* File URLs, private windows and embedded previews may deny storage. */ }
  function saveStyle() {
    try { window.localStorage.setItem(prefKey, JSON.stringify({outfit:outfitSelect.value, sync:deskCheck.checked})); } catch { /* session-only is fine */ }
  }

  // A score entry is a held, readable pose, not a particle or a continuous notification.
  const shot = (key, secs, label, line) => ({key, secs, label, line});
  const SCORES = {
    routine: [shot('idle',3.2,'留个空位','清单摊好了。第一格，留给你来勾。'),
      shot('focus',3.1,'点名清单','它垂眼数过那几格：一件、一件，慢慢来。'),
      shot('wink',2.1,'对上暗号','清单没丢。它朝你挤了一下眼。')],
    work: [shot('focus',4.2,'核对样片','眼睛盯着样片，小手跟过去，把这一格看完。'),
      shot('ponder',2.4,'停在这一格','它没有急着翻页：这里的轮廓，再看一眼。'),
      shot('eureka',1.8,'找到偏差','小手忽然一抬。嗯，就是刚刚那一格！'),
      shot('focus',2.8,'回到样片','发现记好了。收回小手，继续往下看。')],
    consult: [shot('ponder',2.8,'接住问题','一只小手托住下巴：这件事，可以从哪里想起？'),
      shot('listen',2.6,'听你补一句','刚想到一半，它又停下来，让你把话说完。'),
      shot('eureka',2.0,'换个角度','两条线接上了！它抬起小手，像在空中补上最后一笔。'),
      shot('reassure',2.9,'把线索递来','它把手放低：先试这一小步，好不好？')],
    chat: [shot('listen',3.0,'把话筒给你','茶还热着。它侧过脸，把这一拍留给你。'),
      shot('wink',2.0,'交换暗号','听到熟悉的那一句，它悄悄挤了一下眼。'),
      shot('purr',3.3,'在这儿陪着','两只小手收回来。就算不说话，它也在听。')]
  };
  const nightRoutine = shot('yawn',3.2,'夜班慢半拍','清单还在。它眯眼打了个小哈欠，没催你。');
  const windowRoutine = {
    rain:shot('listen',3.2,'听雨点名','雨敲在玻璃上。它停一拍，像在听谁点名。'),
    snow:shot('ponder',3.2,'数一片雪','窗上又多一片白。它托着下巴，数丢了也不着急。'),
    wind:shot('listen',3.2,'听见风了','窗外有风经过。它先侧耳，再回头看你。')
  };
  const notice = shot('listen',1.12,'叫到我啦','先循声望过来，再把小手抬到脸侧：我在。');
  const attention = shot('reassure',1.48,'轮到你说','小手停在半空。它在等你的下一句话。');
  const workingCall = shot('focus',.84,'给样片留个记号','它没有立刻扭头：先把看到哪一格记住。');
  const nightCall = shot('yawn',.95,'慢一拍应声','眼皮还沉着。它揉揉脸，循着声音醒过来。');
  const soothe = shot('purr',2.10,'掌心休息站','它往掌心的方向轻轻一歪，眼睛弯了起来。');
  const forgiven = shot('reassure',1.8,'好啦，和好','两只小手松开了。它慢慢把脸转回来。');
  const thankful = shot('cheer',1.55,'小手都举起来','先压低一点，再把两只小手举过肩：谢谢你！');
  const bashful = shot('purr',1.50,'偷偷高兴','它把小手放回脸边，笑意还没收好。');
  const startled = shot('startle',.95,'吓了一小跳','手先缩，眼睛才睁圆：咦，是你？');
  const counted = shot('reassure',1.7,'缓过劲来','它试探地放下一只小手，发现只是虚惊一场。');
  const cross = shot('ponder',2.15,'我也要歇一拍','它把小手收紧，歪着脸：刚才那一下，我可记着。');

  let task = 'routine', taskStart = timeNow(), sceneStart = taskStart, reaction = null, moodUntil = 0, feeling = 'calm';
  let lastPoke = -Infinity, pokes = 0;
  const localClock = {minute:-1, period:'day', season:'spring'};
  function clockFor(date) {
    const h = date.getHours(), month = date.getMonth();
    return {period:h >= 5 && h < 9 ? 'morning' : h >= 9 && h < 17 ? 'day' : h >= 17 && h < 20 ? 'dusk' : 'night',
      season:month >= 2 && month < 5 ? 'spring' : month >= 5 && month < 8 ? 'summer' : month >= 8 && month < 11 ? 'autumn' : 'winter'};
  }
  function stateAt(t) {
    const minute = Math.floor(Date.now() / 60000);
    if (minute !== localClock.minute) Object.assign(localClock, clockFor(new Date()), {minute});
    const period = periodSelect.value === 'auto' ? localClock.period : periodSelect.value;
    const season = seasonSelect.value === 'auto' ? localClock.season : seasonSelect.value;
    const weather = weatherSelect.value, outfit = outfitSelect.value;
    const resolvedOutfit = outfit === 'auto' ? SEASON_COSTUME[season] : outfit;
    const manualMood = moodSelect?.value;
    const baseline = manualMood && manualMood !== 'auto' ? manualMood : (period === 'night' || (task === 'work' && t-taskStart > 180)) ? 'tired' :
      ((period === 'morning' || task === 'chat') && weather === 'clear' && task !== 'work') ? 'bright' : 'calm';
    const mood = (manualMood && manualMood !== 'auto') ? ((reaction && t < reaction.end && reaction.mood) || baseline) : (t < moodUntil ? feeling : baseline);
    return {task, period, season, weather, outfit, resolvedOutfit, mood};
  }
  function whichFrame(s, t, freeze) {
    // Manual gestures expire in real time even offscreen. Reduced motion gets one still per
    // gesture; no unsolicited flipbook, squash animation or shower passes through the pane.
    const shotFor = (score, i, ambient) => ambient && i === 0 && s.task === 'routine'
      ? (s.period === 'night' ? nightRoutine : windowRoutine[s.weather] || score[i]) : score[i];
    function frame(score, elapsed, ambient) {
      if (freeze) {
        const i = !ambient && reaction?.act === 'call' ? score.findIndex(f => f.key === 'listen') : 0;
        const item = shotFor(score, Math.max(i,0), ambient);
        return {key:item.key, p:.54, label:item.label, line:item.line, i:Math.max(i,0), count:score.length};
      }
      let cursor = elapsed;
      for (let i=0; i<score.length; i++) {
        const item = shotFor(score, i, ambient);
        if (cursor < item.secs || i === score.length-1) return {key:item.key, p:Math.max(0,Math.min(1,cursor/item.secs)), label:item.label, line:item.line, i, count:score.length};
        cursor -= item.secs;
      }
    }
    if (reaction && t < reaction.end) return frame(reaction.score, Math.max(0,t-reaction.start), false);
    const score = SCORES[s.task], total = score.reduce((n,f)=>n+f.secs,0);
    const since = Math.max(sceneStart, reaction?.end || 0);
    return frame(score, Math.max(0,t-since) % total, true);
  }
  function snap(t=timeNow(), freeze=still()) {
    const s = stateAt(t); const b = whichFrame(s,t,freeze);
    return {state:s, beat:b};
  }
  function caption(s, b) {
    write(stateLabel, `${NAMES.task[s.task]} · ${NAMES.mood[s.mood]}`);
    write(beatLabel, b.label); write(lineLabel, b.line);
    write(costumeLabel, `${NAMES.season[s.season]} · ${NAMES.period[s.period]} · ${NAMES.weather[s.weather]} ／ ${NAMES.outfit[s.resolvedOutfit]}${s.outfit === 'auto' ? '（随季节）' : '（自选）'}`);
  }
  function syncSpeech(intro) {
    const {state,beat} = snap(); caption(state, beat);
    if (intro) write(live, `${intro}。${beat.label}：${beat.line}`);
  }
  function chooseTask(next) {
    if (!Object.hasOwn(SCORES,next)) return;
    task = next; sceneStart = taskStart = timeNow(); reaction = null;
    taskButtons.forEach(b => b.setAttribute('aria-pressed', String(b.dataset.task === task)));
    syncSpeech(`情境切换到${NAMES.task[task]}`);
  }
  function gesture(act) {
    const t=timeNow(), s=stateAt(t); let score, transientMood=null;
    if (act === 'call') score = task === 'work' ? [workingCall,notice,attention] : s.period === 'night' ? [nightCall,notice,attention] : [notice,attention];
    else if (act === 'poke') {
      pokes = t-lastPoke <= 8 ? pokes+1 : 1; lastPoke=t;
      if (pokes >= 2) { transientMood=feeling='grumpy'; moodUntil=t+14; score=[startled,cross]; }
      else score=[startled,counted];
    } else if (act === 'pat' || act === 'praise') {
      score = act === 'pat' ? (s.mood === 'grumpy' ? [forgiven,soothe] : [soothe,forgiven]) : [thankful,bashful];
      pokes=0; lastPoke=-Infinity; transientMood=feeling=act === 'pat' && s.mood === 'grumpy' ? 'calm' : 'bright'; moodUntil=t+(act === 'pat' ? 18 : 28);
    } else return;
    reaction = {act, start:t, end:t+score.reduce((n,f)=>n+f.secs,0), score, mood:transientMood};
    syncSpeech({pat:'摸摸它',call:'叫了它一声',praise:'夸了它一句',poke:'轻轻戳了一下'}[act]);
  }
  // Small, ordered vocabulary, deliberately not a chat model. Questions about a work topic
  // mean consultation; explicit chat openers (「聊聊工作」) mean chat, not simulated work.
  function classify(raw) {
    const q = String(raw || '').trim().slice(0,180).toLowerCase();
    if (!q || /(?:不要|别再|别|禁止)\s*(?:戳|摸|夸|叫|打扰)|\b(?:do not|don't|stop) (?:poke|pat|call|praise)/i.test(q)) return null;
    if (/^(?:重来|重新候场|重新开始|重置心情|reset)[！!.。\s]*$/i.test(q)) return ['reset'];
    if (/夸夸|夸你|真棒|好棒|干得漂亮|做得好|辛苦了|谢谢|\b(?:praise|well done|thank you|good job)\b/.test(q)) return ['act','praise'];
    if (/摸摸|摸头|摸一下|顺毛|消消气|\b(?:pat|pet|soothe)\b/.test(q)) return ['act','pat'];
    if (/戳戳|戳一下|戳你|\bpoke\b/.test(q)) return ['act','poke'];
    if (/叫它|叫你|听我说|在吗|在不在|\b(?:call|listen)\b/.test(q)) return ['act','call'];
    if (/聊聊|聊天|闲聊|陪我|说说话|讲个笑话|你好|早安|晚安|\b(?:chat|talk|hello|hi)\b/.test(q)) return ['task','chat'];
    if (/咨询|请教|建议|为什么|为何|怎么|如何|能否|是否|想想|想一想|有没有|哪[一个种]|帮我想|\b(?:consult|advice|why|how|question|recommend)\b/.test(q)) return ['task','consult'];
    if (/工作|干活|渲染|建模|模型|动画|绑定|检查|导出|保存|修复|调参|材质|排查|写代码|\b(?:work|render|model|animate|debug|export|save)\b/.test(q)) return ['task','work'];
    if (/日常|待机|休息|清单|待办|整理|歇一[下会儿]|\b(?:idle|routine|rest|checklist)\b/.test(q)) return ['task','routine'];
    return null;
  }
  taskButtons.forEach(b=>b.addEventListener('click',()=>chooseTask(b.dataset.task)));
  actButtons.forEach(b=>b.addEventListener('click',()=>gesture(b.dataset.act)));
  for (const el of [periodSelect,weatherSelect,seasonSelect,outfitSelect,moodSelect].filter(Boolean)) el.addEventListener('change', () => {
    if (el === outfitSelect) saveStyle();
    const s=stateAt(timeNow());
    syncSpeech(el === moodSelect ? `心情设为${moodSelect.value === 'auto' ? '随情境' : NAMES.mood[moodSelect.value]}` : el === outfitSelect ? `造型换成${NAMES.outfit[s.resolvedOutfit]}` : `布景换成${NAMES.season[s.season]}季、${NAMES.period[s.period]}、${NAMES.weather[s.weather]}`);
  });
  deskCheck.addEventListener('change',()=>{ saveStyle(); write(live,deskCheck.checked ? '心情和装扮已带到键鼠桌面。' : '键鼠桌面已恢复原版造型。'); });
  cmd.addEventListener('input',()=>{ write(hint,hintDefault); cmd.removeAttribute('aria-invalid'); });
  let composing = false;
  cmd.addEventListener('compositionstart',()=>{composing=true;}); cmd.addEventListener('compositionend',()=>{composing=false;});
  form.addEventListener('submit',e=>{
    e.preventDefault(); if (composing) return;
    const result=classify(cmd.value);
    if (!result) {
      const message=cmd.value.trim() ? '没有匹配到关键词。试试「继续工作」「帮我想想」或「聊聊」。' : '先写一句，例如「休息一下」；也可以直接点选情境。';
      write(hint,message); write(live,message); cmd.setAttribute('aria-invalid','true'); return;
    }
    cmd.value=''; cmd.removeAttribute('aria-invalid'); write(hint,hintDefault);
    if (result[0] === 'task') chooseTask(result[1]);
    else if (result[0] === 'act') gesture(result[1]);
    else { feeling='calm'; moodUntil=0; pokes=0; lastPoke=-Infinity; chooseTask('routine'); }
  });

  // Only the theatre owns actions and reaction marks. The desk consumes an immutable snapshot
  // of the look; it always owns human-yield, capture, equipment gaze and hand placement.
  window.VoxyTheatre = Object.freeze({deskState() {
    if (!deskCheck.checked) return null;
    const {state,beat}=snap(); return {...state, beat:{key:beat.key,p:beat.p}};
  }});

  // One quiet, physical set: cut-paper light, an inset sash window, a shared drawing bench.
  // Room inks are muted; the original cyan body remains the panel's dominant colour.
  const roomInk = '#3b5059', paper = '#fff8e7', TAU2 = Math.PI*2;
  const palettes = {
    morning:{wall:'#f6ecd6',light:'#fff5df',floor:'#e4d7b9',sky:'#c7e0dd',haze:'#e9eee1',roof:'#90ada9',marks:'#789996',disc:'#f4c78c'},
    day:{wall:'#f5efdc',light:'#fff9e8',floor:'#e6ddc7',sky:'#c2dddf',haze:'#e7eeea',roof:'#91afb4',marks:'#78999e',disc:'#f4d498'},
    dusk:{wall:'#eedbc8',light:'#f9e8cd',floor:'#d5c3af',sky:'#e4bbad',haze:'#eed5b7',roof:'#ab9496',marks:'#997d80',disc:'#ffdc91'},
    night:{wall:'#c7cdd1',light:'#d5dcdd',floor:'#b5bec0',sky:'#34556a',haze:'#69838c',roof:'#4d6875',marks:'#b6c8c7',disc:'#ffedbf'}
  };
  function stroke(c, pts, colour, width) {
    c.beginPath(); c.moveTo(pts[0],pts[1]); for(let i=2;i<pts.length;i+=2)c.lineTo(pts[i],pts[i+1]);
    c.strokeStyle=colour; c.lineWidth=width; c.stroke();
  }
  function polygon(c, pts, fill, outline, width=1) {
    c.beginPath();c.moveTo(pts[0],pts[1]); for(let i=2;i<pts.length;i+=2)c.lineTo(pts[i],pts[i+1]);c.closePath();
    c.fillStyle=fill;c.fill(); if(outline){c.strokeStyle=outline;c.lineWidth=width;c.stroke();}
  }
  function pill(c,x,y,w,h,rad,fill,edge,weight=1) {
    c.beginPath();c.roundRect(x,y,w,h,rad);if(fill){c.fillStyle=fill;c.fill();}if(edge){c.lineWidth=weight;c.strokeStyle=edge;c.stroke();}
  }
  function disc(c,x,y,rx,ry,fill,edge,weight=1) {
    c.beginPath();c.ellipse(x,y,rx,ry,0,0,TAU2);c.fillStyle=fill;c.fill();if(edge){c.strokeStyle=edge;c.lineWidth=weight;c.stroke();}
  }
  function windowBox(w,h) {
    const ww=Math.min(w*.37,h*.93), wh=h*.55;
    return {x:w*.066,y:h*.16,w:ww,h:wh,rad:Math.min(ww*.20,wh*.28),f:Math.max(2,Math.min(4.5,h*.011))};
  }
  function pane(c,b,inset=0) {
    c.beginPath(); const r=Math.max(.1,b.rad-inset);
    c.roundRect(b.x+inset,b.y+inset,b.w-2*inset,b.h-2*inset,[r,r,0,0]);
  }
  function cloud(c,x,y,u,fill) {
    c.save();c.translate(x,y);c.scale(u,u);c.beginPath();c.moveTo(-23,0);
    c.quadraticCurveTo(-25,-5,-18,-6);c.bezierCurveTo(-16,-17,-4,-15,-1,-9);c.bezierCurveTo(6,-14,16,-12,18,-5);c.quadraticCurveTo(26,-5,25,0);c.closePath();c.fillStyle=fill;c.fill();c.restore();
  }
  function room(c,w,h,s,b) {
    const p=palettes[s.period], f=b.f, night=s.period==='night', horizon=h*.76;
    c.lineCap='round';c.lineJoin='round';c.fillStyle=p.wall;c.fillRect(0,0,w,h);
    // Reflected light is a matte trapezoid, not an animated halo.
    polygon(c,[b.x+b.w*.29,b.y+b.h,b.x+b.w,b.y+b.h*.28,w*.78,horizon,w*.46,horizon],p.light);
    c.save();c.translate(f*.7,f*.8);pane(c,b,-f);c.fillStyle=night?'#9ca8ac':'#d4c8ad';c.fill();c.restore();
    pane(c,b,-f*.65);c.fillStyle=paper;c.fill();c.lineWidth=f*.46;c.strokeStyle=roomInk;c.stroke();
    c.save();pane(c,b,f*.75);c.clip();c.fillStyle=p.sky;c.fillRect(b.x,b.y,b.w,b.h);
    const orb=Math.min(b.w,b.h)*.111, ox=b.x+b.w*({morning:.23,day:.71,dusk:.76,night:.34}[s.period]), oy=b.y+b.h*({morning:.57,day:.25,dusk:.67,night:.27}[s.period]);
    if(night){disc(c,ox,oy,orb,orb,p.disc);disc(c,ox+orb*.48,oy-orb*.37,orb*.85,orb*.85,p.sky);
      for(const [u,v,k] of [[.17,.42,1],[.59,.16,1.1],[.83,.32,1],[.68,.49,.7]])disc(c,b.x+u*b.w,b.y+v*b.h,k*f*.28,k*f*.28,p.disc);
    }else {disc(c,ox,oy,orb,orb,p.disc);if(s.weather==='clear'&&s.period==='day'){
      for(let i=0;i<8;i++){const a=i*Math.PI/4;stroke(c,[ox+Math.cos(a)*orb*1.28,oy+Math.sin(a)*orb*1.28,ox+Math.cos(a)*orb*1.48,oy+Math.sin(a)*orb*1.48],p.disc,Math.max(1,f*.28));}}
    }
    if(s.weather!=='clear'||!night){const u=Math.min(b.w/135,b.h/88);cloud(c,b.x+b.w*.31,b.y+b.h*(s.weather==='clear'?.38:.32),u*.72,p.haze);cloud(c,b.x+b.w*.85,b.y+b.h*.52,u*.95,p.haze);}
    // A tiny fixed street, not another moving character: stepped roofs, chimneys, no labels.
    const roofs=[0,.80,.15,.80,.15,.68,.22,.63,.29,.68,.29,.86,.42,.86,.42,.77,.58,.77,.58,.67,.63,.67,.63,.62,.67,.62,.67,.67,.74,.67,.74,.78,.88,.78,.88,.71,1,.71,1,1,0,1];
    polygon(c,roofs.map((v,i)=>i%2?b.y+b.h*v:b.x+b.w*v),p.roof);
    for(const [x,y] of [[.18,.76],[.23,.76],[.47,.82],[.63,.77],[.67,.77],[.92,.79]]){
      c.fillStyle=night?'#e6d5aa':p.haze;c.fillRect(b.x+x*b.w,b.y+y*b.h,f*.50,f*.76);
    }
    c.restore();pane(c,b,f*.75);c.lineWidth=f*.36;c.strokeStyle=roomInk;c.stroke();
    const mx=b.x+b.w*.54, my=b.y+b.h*.63;
    for(const size of [f*1.06,f*.58]){
      const colour=size>f?roomInk:paper;
      stroke(c,[mx,b.y+f,mx,b.y+b.h-f],colour,size);stroke(c,[b.x+f,my,b.x+b.w-f,my],colour,size);
    }
    pill(c,b.x-f*1.55,b.y+b.h-f*.2,b.w+f*3.1,f*1.5,f*.40,paper,roomInk,f*.45);
    // Raised bench lip and a few irregular pencil cuts anchor the foot, never the crown.
    c.fillStyle=p.floor;c.fillRect(0,horizon,w,h-horizon);stroke(c,[0,horizon,w,horizon],'#85918a',Math.max(1,h*.003));
    const lip=h*.945;polygon(c,[0,lip,w,lip,w,h,0,h],night?'#acb6b8':'#dacdb7');stroke(c,[0,lip,w,lip],'#a49f92',Math.max(.8,h*.003));
    for(const [u,v,d] of [[.026,.85,.041],[.080,.85,.011],[.16,.915,.057],[.87,.896,.038],[.921,.896,.009]])stroke(c,[w*u,h*v,w*(u+d),h*v],night?'#939fa0':'#bdb7a3',Math.max(.7,h*.0028));
    // Bookbinder's registration ticks keep the scene feeling like a printed acting plate.
    const m=Math.max(10,h*.048), len=h*.027;
    stroke(c,[w-m-len,m,w-m,m,w-m,m+len],'#849291',1.1);
  }
  const roomCache=document.createElement('canvas'); let cached='',cachedBox;
  function backdrop(c,w,h,s) {
    const id=[canvas.width,canvas.height,w,h,s.period,s.weather].join('|');
    if(id!==cached){roomCache.width=canvas.width;roomCache.height=canvas.height;
      const g=roomCache.getContext('2d');g.setTransform(roomCache.width/w,0,0,roomCache.height/h,0,0);
      cachedBox=windowBox(w,h);room(g,w,h,s,cachedBox);cached=id;
    }
    c.drawImage(roomCache,0,0,w,h);return cachedBox;
  }
  function forecast(c,b,s,t) {
    if(s.weather==='clear')return;
    const {x,y,w,h,f}=b, mx=x+w*.54,my=y+h*.63;
    c.save();pane(c,b,f);c.clip();
    // Keep marks behind each mullion. These three lines are the only moving environment ink.
    c.beginPath();for(const [a,aw] of [[x,mx-x-f],[mx+f,x+w-mx-f]])for(const [b0,bh] of [[y,my-y-f],[my+f,y+h-my-f]])c.rect(a,b0,aw,bh);c.clip();
    c.lineCap='round';const col=s.period==='night'?'#ccdddb':'#718f96';c.globalAlpha=.82;
    if(s.weather==='wind'){
      for(let i=0;i<3;i++){
        const u=(i*.217+.06+t*.029)%1, yy=y+h*(.26+i*.16),xx=x+w*(u*1.35-.24);
        c.beginPath();c.moveTo(xx,yy);c.bezierCurveTo(xx+w*.075,yy-h*.009,xx+w*.14,yy+h*.022,xx+w*.178,yy-h*.010);
        c.quadraticCurveTo(xx+w*.202,yy-h*.028,xx+w*.179,yy-h*.034);c.strokeStyle=col;c.lineWidth=Math.max(.95,f*.33);c.stroke();
      }
    }else for(let i=0;i<(s.weather==='snow'?11:12);i++){
      const v=(i*.217+t*(s.weather==='rain'?.125:.046))%1;
      const u=(i*.433+.07+(s.weather==='rain'?-.12*v:.016*Math.sin(i+t*.58))+1)%1, xx=x+w*u,yy=y+h*v;
      if(s.weather==='rain')stroke(c,[xx,yy,xx-w*.018,yy+h*.075],col,Math.max(.95,f*.34));
      else {const size=Math.max(1.25,f*(i%3===1?.64:.43));disc(c,xx,yy,size,size,'#fffdf1','#9cafb2',.5);}
    }
    c.restore();
  }
  // The strip is a physical render proof, NOT a second keyboard. All four props are drawn
  // before the paws and remain near the foot plane. They never obscure the acting silhouette.
  function prop(c,v,task) {
    const r=v.r,x=v.x,y=v.y;
    c.save();c.translate(x,y);c.scale(r,r);c.lineJoin='round';c.lineCap='round';
    const wire='#526871',wash='#bbd1ce',buff='#f0ddaf';
    if(task==='chat'){
      c.translate(-1.57,.026);disc(c,.015,.03,.29,.054,'rgba(48,65,69,.17)');disc(c,0,-.012,.29,.052,paper,wire,.018);
      c.beginPath();c.ellipse(.17,-.186,.088,.082,-.20,0,TAU2);c.strokeStyle=wire;c.lineWidth=.054;c.stroke();c.strokeStyle=paper;c.lineWidth=.024;c.stroke();
      c.beginPath();c.moveTo(-.175,-.282);c.lineTo(-.154,-.101);c.quadraticCurveTo(-.12,.002,0,-.006);c.quadraticCurveTo(.13,-.006,.145,-.108);c.lineTo(.166,-.280);c.closePath();c.fillStyle=paper;c.fill();c.strokeStyle=wire;c.lineWidth=.018;c.stroke();
      disc(c,-.005,-.278,.170,.049,paper,wire,.018);disc(c,-.005,-.275,.138,.028,'#a78965');stroke(c,[-.097,-.140,-.081,-.095],wash,.022);
    }else if(task==='consult'){
      c.translate(1.12,.042);polygon(c,[-.30,.015,.57,-.005,.72,.040,-.20,.065],'rgba(48,65,69,.14)');
      polygon(c,[-.36,-.21,-.045,-.27,.23,-.18,.48,-.24,.59,-.01,.28,.045,-.04,-.033,-.30,.048],paper,wire,.019);
      polygon(c,[-.045,-.27,.23,-.18,.28,.045,-.04,-.033],wash);stroke(c,[-.045,-.27,-.04,-.033],wire,.012);stroke(c,[.23,-.18,.28,.045],wire,.012);
      stroke(c,[-.23,-.095,-.12,-.16,.05,-.11,.16,-.13,.29,-.07,.44,-.13],wire,.020);disc(c,-.23,-.095,.026,.026,buff,wire,.011);disc(c,.44,-.13,.027,.027,buff,wire,.011);
    }else if(task==='work'){
      c.translate(1.00,.014);c.transform(1,-.06,.39,.65,0,0);
      pill(c,-.28,-.139,1.03,.256,.018,'#8c9b98');pill(c,-.30,-.175,1.03,.256,.018,'#475b65',roomInk,.012);
      for(let i=0;i<3;i++){
        const left=-.255+i*.325;polyFrame(left,i);
      }
      function polyFrame(left,i){
        c.fillStyle=paper;c.fillRect(left,-.122,.276,.15);
        polygon(c,[left+.018,.017,left+.101,-.08+i*.014,left+.165,-.033,left+.215,-.074,left+.257,.017],wash);
        for(const yy of [-.15,.045])for(let j=0;j<4;j++){c.fillStyle=buff;c.fillRect(left+.025+j*.066,yy,.022,.012);}
      }
    }else{
      c.translate(1.17,.036);c.transform(1,-.10,.48,.56,0,0);
      pill(c,-.36,-.35,.77,.47,.027,'#c4c4ac',wire,.019);pill(c,-.31,-.32,.68,.38,.01,paper,wire,.012);
      pill(c,-.12,-.39,.25,.098,.024,wash,wire,.015);
      for(let j=0;j<2;j++){const yy=-.21+j*.14;stroke(c,[-.20,yy,-.17,yy+.04,-.11,yy-.04],wire,.020);stroke(c,[-.055,yy+.005,.225-j*.06,yy+.005],'#8d9b92',.018);}
    }
    c.restore();
  }

  syncSpeech();
  let lastStageAt=-Infinity;
  addLoop(canvas,(dt) => {
    const {ctx:c,w,h}=fitCanvas(canvas); if(w<12||h<12)return;
    const now=timeNow(); stageOpts.reduced=still();
    // No catch-up steps after a background tab or an offscreen canvas. State and bounded
    // reactions resolve against the clock, animation resumes on one clean, legible drawing.
    if(now-lastStageAt>2 && lastStageAt!==-Infinity) { sceneStart=now; actor.handsReady=false; }
    lastStageAt=now;
    const {state,beat}=snap(now,stageOpts.reduced), t=stageOpts.reduced?1.18:now;
    const box=backdrop(c,w,h,state);forecast(c,box,state,t);
    // The narrow-panel limit includes the widest proof card / waving paw, not just the body.
    const r=Math.min(h*.255,w*.195), base=h*.82;
    actor.r=r;actor.x=w*.605;actor.y=base;
    disc(c,actor.x+r*.045,base+r*.036,r*1.17,r*.093,'rgba(47,64,70,.16)');
    prop(c,actor,task);
    acting.pose(actor,state,beat,t,stageOpts);actor.update(dt);actor.draw(c);
    acting.costume(c,actor,state,stageOpts);acting.accent(c,actor,state,beat,t,stageOpts);
    caption(state,beat);
  });
})();
