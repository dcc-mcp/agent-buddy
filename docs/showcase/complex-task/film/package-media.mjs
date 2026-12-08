// Stream-copy the checked HyperFrames render; add an optional, named English subtitle track.
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {dirname,join} from 'node:path';
const here=dirname(fileURLToPath(import.meta.url)), root=dirname(here);
const video=join(root,'operation-replay.mp4'),vtt=join(root,'operation-replay.vtt');
function ff(args){const p=spawnSync('ffmpeg',['-nostdin','-v','error','-y',...args],{stdio:'inherit'});if(p.error)throw p.error;if(p.status!==0)throw Error(`FFmpeg failed (${p.status})`);}
ff(['-i',join(here,'renders','picture.mp4'),'-i',vtt,'-map','0:v:0','-map','1:s:0','-c:v','copy','-c:s','mov_text','-metadata:s:s:0','language=eng','-metadata:s:s:0','handler_name=English captions','-disposition:s:0','0','-movflags','+faststart',video]);
ff(['-ss','36.25','-i',video,'-frames:v','1','-q:v','2',join(root,'operation-replay-poster.jpg')]);
