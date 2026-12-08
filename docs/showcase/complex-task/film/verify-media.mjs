// Check the asset people actually download, independently of the HyperFrames source checks.
import {spawnSync} from 'node:child_process';
import {readFileSync} from 'node:fs';import {fileURLToPath} from 'node:url';import {dirname,join} from 'node:path';import assert from 'node:assert/strict';
const dir=dirname(fileURLToPath(import.meta.url)),root=dirname(dir),film=join(root,'operation-replay.mp4');
function run(bin,args){const p=spawnSync(bin,args,{encoding:'utf8',maxBuffer:4e6});if(p.error)throw p.error;assert.equal(p.status,0,p.stderr);return p;}
const cues=JSON.parse(readFileSync(join(dir,'cues.json'),'utf8')),duration=cues.reduce((a,b)=>a+b.duration,0),spin=cues.findIndex(c=>c.view==='turn'),start=cues.slice(0,spin).reduce((a,b)=>a+b.duration,0);
const meta=JSON.parse(run('ffprobe',['-v','error','-show_entries','stream=codec_name,width,height,nb_frames,r_frame_rate:stream_tags=language:format=duration','-of','json',film]).stdout),v=meta.streams.find(s=>s.codec_name==='h264'),sub=meta.streams.find(s=>s.codec_name==='mov_text');
assert(v&&sub);assert.deepEqual([v.width,v.height,v.r_frame_rate,Number(v.nb_frames)],[1280,720,'24/1',duration*24]);assert.equal(Number(meta.format.duration),duration);assert.equal(sub.tags.language,'eng');
const decoded=run('ffmpeg',['-v','error','-i',film,'-map','0:s:0','-f','webvtt','-']).stdout;for(const cue of cues)assert(decoded.includes(cue.caption),`missing caption: ${cue.id}`);
// Compare just the photographic insert, not the frame counters, buddy or progress strip.
const graph='[0:v]crop=w=648:h=364:x=48:y=161:exact=1,format=yuv420p,setpts=PTS-STARTPTS[a];[1:v]scale=648:364:flags=bicubic,format=yuv420p,setpts=PTS-STARTPTS[b];[a][b]ssim';
const log=run('ffmpeg',['-nostdin','-hide_banner','-ss',String(start),'-t',String(cues[spin].duration),'-i',film,'-i',join(root,'blender','turntable.mp4'),'-lavfi',graph,'-an','-f','null','-']).stderr;
const match=log.match(/All:([.\d]+)/);assert(match,log.slice(-1500));const ssim=Number(match[1]);assert(ssim>.85,`embedded turntable SSIM ${ssim} is too low`);
console.log(JSON.stringify({video:{width:v.width,height:v.height,fps:24,frames:Number(v.nb_frames),duration},caption_count:cues.length,source_turntable_ssim:ssim},null,2));
