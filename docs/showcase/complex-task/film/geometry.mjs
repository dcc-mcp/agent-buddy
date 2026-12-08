// Geometry is in the active surface's local coordinate system, never desktop pixels.
export const W = 864, H = 416;
export const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
export function point({x,y}) {
  if (![x,y].every(Number.isFinite) || x<0 || y<0 || x>1 || y>1) throw Error('target must be normalized in [0,1]');
  return {x:x*W,y:y*H};
}
const overlap = (a,b) => Math.max(0,Math.min(a.x+a.w,b.x+b.w)-Math.max(a.x,b.x)) * Math.max(0,Math.min(a.y+a.h,b.y+b.h)-Math.max(a.y,b.y));
// Score four quadrants; clamp BEFORE testing the occupied rectangles. Placement is deterministic.
export function place(p, obstacles=[], size={w:72,h:29}) {
  const {w,h}=size, gap=12;
  const candidates=[[gap,gap],[-w-gap,gap],[gap,-h-gap],[-w-gap,-h-gap]].map(([dx,dy],i)=>{
    const q={x:clamp(p.x+dx,4,W-w-4),y:clamp(p.y+dy,4,H-h-4),w,h};
    const target={x:p.x-8,y:p.y-8,w:16,h:16};
    return {q,cost:obstacles.reduce((s,b)=>s+overlap(q,b),0)+4*overlap(q,target)+i*.02};
  });
  return candidates.sort((a,b)=>a.cost-b.cost)[0].q;
}
// The eased progression starts and stops at rest; a small perpendicular bend avoids robotic diagonals.
export function travel(a,b,f) {
  const t=clamp(f,0,1), s=t*t*(3-2*t), dx=b.x-a.x,dy=b.y-a.y,len=Math.hypot(dx,dy),bend=Math.min(48,len*.11)*4*s*(1-s);
  return {x:clamp(a.x+s*dx-(len?dy/len:0)*bend,0,W),y:clamp(a.y+s*dy+(len?dx/len:0)*bend,0,H)};
}
