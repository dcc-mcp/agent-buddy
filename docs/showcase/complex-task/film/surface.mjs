// Original editorial surfaces, not reconstructions of an OS, website, terminal, or native overlay.
export const esc = s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const text = (x,y,s,k)=>`<text x="${x}" y="${y}" class="${k}">${esc(s)}</text>`;
const line = (x,y,X,Y,color='#446259',width=1,dash='')=>`<line x1="${x}" y1="${y}" x2="${X}" y2="${Y}" stroke="${color}" stroke-width="${width}" stroke-dasharray="${dash}"/>`;
const sourceColors={cua:'#86efd9',cli:'#ffd081',mcp:'#d9baff'};
export const tint=src=>sourceColors[src];
export function sprite(color,base='cua') {
 // A reference mini-Voxy: beveled voxel, bright inset eyes, free hands, a different tool silhouette for each transport.
 const shape=base==='cua'?'<path d="M0,0 l2,21 6,-6 5,9 4,-2 -5,-9 9,-1z" fill="#f7fcf7" stroke="#10251e" stroke-width="2"/>':base==='cli'?'<rect x="-1" y="-1" width="27" height="22" rx="4" fill="#1b231b" stroke="currentColor" stroke-width="2"/><path d="m5 5 5 4 -5 4 m7 0h7" fill="none" stroke="currentColor" stroke-width="2.5"/>':'<path d="m12 -3 12 7v13l-12 7 -12 -7V4z" fill="#221b30" stroke="currentColor" stroke-width="2"/><path d="m6 7 6 -3 6 3v7l-6 3 -6 -3z M6 7l6 3 6 -3 m-6 3v7" fill="none" stroke="currentColor" stroke-width="1.6"/>';
 return {pointer:`<svg width="32" height="32" viewBox="-3 -4 32 32" style="color:${color}" aria-hidden="true">${shape}</svg>`,buddy:`<svg width="40" height="34" viewBox="0 0 48 40" aria-hidden="true"><path d="M8 11l6-6h23l4 6v17l-5 6H14l-6-5z" fill="${color}" stroke="#172823" stroke-width="2"/><path d="m9 12 5 4v13l-5-2z M14 29h21l5-5-4 9H15z" fill="#16352f" opacity=".38"/><rect x="15" y="13" width="8" height="10" rx="2.5" fill="#f5faf2"/><rect x="27" y="13" width="8" height="10" rx="2.5" fill="#f5faf2"/><rect x="18" y="15" width="4" height="6" rx="1.4" fill="#132c25"/><rect x="30" y="15" width="4" height="6" rx="1.4" fill="#132c25"/><rect x="1" y="21" width="7" height="9" rx="3" fill="${color}" stroke="#152820" stroke-width="2"/><rect x="40" y="18" width="7" height="9" rx="3" fill="${color}" stroke="#152820" stroke-width="2"/></svg>`};
}
export function plate(b, e){
 const v=b.view,c=tint(e.source),id=b.id, f=b.rows??[];
 const label=(x,y,s)=>text(x,y,s,'micro');
 let inner=label(30,35,b.surface.toUpperCase())+line(30,55,834,55);
 if(v==='route'){
   const tabs=b.tabs??['Search','Reference'];
   tabs.forEach((t,i)=>{const x=44+i*245,active=i===b.tab;inner+=`<rect x="${x}" y="80" width="224" height="44" rx="7" fill="${active?'#35534b':'#203b33'}" stroke="${active?'#86efd9':'none'}" stroke-width="${active?2:0}"/>`+text(x+15,108,`${String(i+1).padStart(2,'0')}  ${t}`,active?'tab chosen':'tab');});
   inner+=label(53,168,b.kicker)+text(53,225,b.primary,'large');
   f.forEach((s,i)=>{const y=267+i*50;inner+=line(55,y+13,795,y+13)+text(57,y,`0${i+1}`,'number')+text(102,y,s,'body');});
 }else if(v==='browser-proof'){
   inner+=label(44,99,b.kicker)+text(43,145,b.primary,'command')+text(45,382,b.rows[0],'small');
 }else if(v==='command'){
   inner+=label(54,109,b.kicker)+text(52,162,b.primary,'command')+line(52,189,812,189);
   f.forEach((s,i)=>{const y=235+i*50;inner+=text(54,y,'›','prompt')+text(92,y,s,'output');});
 }else if(v==='tool'){
   inner+=label(54,108,b.kicker)+text(51,163,b.primary,'large');
   f.forEach((s,i)=>{const y=219+i*50;inner+=line(54,y+12,806,y+12)+text(54,y,s[0],'key')+text(260,y,s[1],'body');});
 }else if(v==='plate' || v==='turn'){
   // Original raster content fills the central 16:9 image without cropping its silhouette.
   // A caption gutter and the outside margin keep overlay labels off the geometry.
   const media=''; // photographic plates are sibling HTML <img> elements for native asset discovery.
   inner=media+line(667,18,667,389)+label(687,47,b.kicker)+text(687,109,b.primary,'aside-title');
   f.forEach((s,i)=>{inner+=text(687,160+i*35,s,'small');});
   if(v==='turn') inner+=`<text id="play-frame" x="687" y="296" class="output">F001</text><text id="play-angle" x="687" y="332" class="small">0.00°</text>`;
   if(v==='turn') inner+=`<path class="sweep" d="m40 372h10l-5 10z" fill="#ffd081"/>`;
   if(b.frame!==undefined){
    inner+=line(45,391,627,391,'#739186',2);
    for(const [i,k] of [1,25,49,73,97].entries()){const x=45+i*(582/4),act=k===b.frame;inner+=`<path d="m${x} ${act?380:386} l${act?9:4} ${act?11:5} -${act?9:4} ${act?11:5} -${act?9:4} -${act?11:5}z" fill="${act?c:'#719388'}"/>`;}
   }
 }else{throw Error('unknown plate '+v);}
 return `<svg class="drawing" width="864" height="416" viewBox="0 0 864 416" role="img" aria-labelledby="name-${id}"><title id="name-${id}">${esc(b.caption)}</title>${inner}</svg>`;
}
