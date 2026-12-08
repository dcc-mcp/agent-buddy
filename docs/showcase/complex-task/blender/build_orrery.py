"""ORRERY / 01 – a new, self-contained Blender 5.x instrument study.

  blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- build --out ./proof
  blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- verify --out ./proof
  blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- frames --out ./proof --frames ./sequence

Never acts on an open UI document. Rendering uses only procedural Blender data.
"""
import argparse
import json
import sys
from math import cos, sin, pi, radians, degrees
from pathlib import Path

import bpy
from mathutils import Vector, Euler

if not bpy.app.background or bpy.data.filepath:
    raise RuntimeError('Run only in a fresh background Blender process with --factory-startup.')
parser = argparse.ArgumentParser()
parser.add_argument('action', choices=('build', 'verify', 'frames'))
parser.add_argument('--out', type=Path, default=Path(__file__).resolve().parent)
parser.add_argument('--frames', type=Path)
parser.add_argument('--device', choices=('CPU','OPTIX'), default='CPU')
args = parser.parse_args(sys.argv[sys.argv.index('--')+1:])
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
blend = out / 'orrery.blend'
KEYS = [(1,0), (25,90), (49,180), (73,270), (97,360)]
ROOT = 'Spindle | Z turntable'
TAU = 2*pi


def device(scene):
    scene.cycles.device = 'CPU'
    if args.device == 'OPTIX':
        pref = bpy.context.preferences.addons['cycles'].preferences
        pref.compute_device_type = 'OPTIX'
        found = pref.get_devices_for_type('OPTIX')
        if not any(d.type == 'OPTIX' for d in found):
            raise RuntimeError('No OptiX device; use --device CPU instead.')
        for d in found:
            d.use = d.type == 'OPTIX'
        scene.cycles.device = 'GPU'


def verify():
    bpy.ops.wm.open_mainfile(filepath=str(blend))
    s = bpy.context.scene
    rig = s.objects[ROOT]
    ad = rig.animation_data
    curve = ad.action.layers[0].strips[0].channelbag(ad.action_slot).fcurves[0]
    assert curve.data_path == 'rotation_euler' and curve.array_index == 2
    keys = [(int(p.co.x),round(degrees(p.co.y),4),p.interpolation) for p in curve.keyframe_points]
    assert keys == [(f,d,'LINEAR') for f,d in KEYS], keys
    observed = {}
    for f in (1,13,25,37,49,61,73,85,96,97):
        s.frame_set(f)
        d = degrees(rig.evaluated_get(bpy.context.evaluated_depsgraph_get()).rotation_euler.z)
        assert abs(d-(f-1)*360/96) < .001, (f,d)
        observed[f] = round(d,4)
    assert (s.frame_start, s.frame_end, s.render.fps) == (1,96,24)
    gem = s.objects['Heliolite | double termination']
    assert gem.parent == rig and len(gem.data.polygons) == 48
    assert not any(im.filepath for im in bpy.data.images if im.source == 'FILE')
    result = dict(host='Blender '+bpy.app.version_string, source='Blender background CLI / bpy; no desktop capture or DCC-MCP authorship',
                  scene=s.name, rig=rig.name, channel='rotation_euler[2]', keyframes=keys, evaluated_z_degrees=observed,
                  playback_frames=[1,96], fps=24, crystal_faces=len(gem.data.polygons),
                  meshes=sum(o.type=='MESH' for o in s.objects), materials=sum(1 for m in bpy.data.materials if m.users),
                  external_file_textures=0, reopened_native_scene=True)
    (out/'verification.json').write_text(json.dumps(result, indent=2)+'\n', encoding='utf-8')
    print('ORRERY_VERIFIED',json.dumps(result))


def build():
    if blend.exists():
        raise RuntimeError('Refusing to overwrite an existing .blend. Choose a new --out directory.')
    bpy.ops.wm.read_factory_settings(use_empty=True)
    s = bpy.context.scene
    s.name = 'ORRERY 01 | heliolite index'
    s.render.engine = 'CYCLES'
    device(s)
    s.cycles.samples = 32
    s.cycles.use_denoising = True
    s.cycles.max_bounces = 7
    s.render.resolution_x, s.render.resolution_y = 1600, 900
    s.render.resolution_percentage = 100
    s.render.image_settings.file_format = 'PNG'
    s.render.image_settings.color_mode = 'RGB'
    s.render.film_transparent = False
    s.render.fps = 24
    s.view_settings.view_transform = 'AgX'
    s.view_settings.look = 'AgX - Medium High Contrast'
    s.world = bpy.data.worlds.new('Blue-hour studio')
    s.world.use_nodes = True
    bg = s.world.node_tree.nodes.get('Background'); bg.inputs['Color'].default_value=(.14,.19,.27,1); bg.inputs['Strength'].default_value=.25

    def collection(name):
        c=bpy.data.collections.new(name);s.collection.children.link(c);return c
    set_col=collection('STUDIO | fixed camera + lights')
    body=collection('01 | graduated instrument base')
    active=collection('02 | heliolite + spindle')
    cage=collection('03 | meridians + riders')
    current = set_col
    wants={}
    def mat(name,color,metal=0,rough=.35,emission=0,trans=0,coat=0):
        m=bpy.data.materials.new(name);m.diffuse_color=(*color,1);m.use_nodes=True
        p=m.node_tree.nodes['Principled BSDF']; i=p.inputs
        for key,val in [('Base Color',(*color,1)),('Metallic',metal),('Roughness',rough),('Transmission Weight',trans),('Coat Weight',coat),('Emission Color',(*color,1)),('Emission Strength',emission)]:i[key].default_value=val
        return m
    clay=mat('Proof / porcelain',(.54,.63,.70),.10,.35)
    porcelain=mat('Mineral | eau de Nil',(.045,.59,.51),.27,.19,.045,.20,.36)
    mineral=[porcelain,mat('Mineral | glacier',(.13,.83,.63),.26,.15,.08,.24,.4),mat('Mineral | petrol',(.019,.35,.47),.32,.18,.03,.20,.38),mat('Mineral | sea glass',(.12,.66,.68),.21,.23,.06,.25,.35)]
    nickel=mat('Brushed titanium',(.20,.26,.31),.8,.29)
    brass=mat('Satin brass',(.67,.33,.083),.8,.23)
    edge=mat('Champagne edge',(.90,.62,.27),.74,.21)
    coal=mat('Midnight enamel',(.025,.063,.082),.54,.27,coat=.45)
    dark=mat('Black ceramic',(.016,.033,.043),.42,.32)
    vermilion=mat('Vermilion enamel',(.94,.115,.039),.35,.25,.10,coat=.46)
    white=mat('Etched index fill',(.81,.83,.73),.32,.3)
    floor=mat('Seamless / ink',(.033,.048,.07),.17,.51)
    def tag(o,name,m=None,parent=None):
        o.name=name
        for c in list(o.users_collection): c.objects.unlink(o)
        current.objects.link(o)
        if parent is not None:o.parent=parent
        if m is not None:
            mats = m if isinstance(m,list) else [m]
            if current == set_col:
                for ma in mats:o.data.materials.append(ma)
            else:
                for ma in mats:o.data.materials.append(clay)
                wants[o]=mats
        return o
    def bevel(o,width):
        if width:
            b=o.modifiers.new('Machined edge radius','BEVEL');b.width=width;b.segments=3
            n=o.modifiers.new('Weighted face normals','WEIGHTED_NORMAL');n.keep_sharp=True
        return o
    def cyl(name,r,depth,z,m,edgew=.018,parent=None,loc=None,rot=None):
        bpy.ops.mesh.primitive_cylinder_add(vertices=112,radius=r,depth=depth,location=loc or (0,0,z))
        o=tag(bpy.context.object,name,m,parent);bevel(o,edgew)
        if rot:o.rotation_euler=rot
        return o
    def ring(name,R,r,pos,m,parent=None,rot=(0,0,0)):
        bpy.ops.mesh.primitive_torus_add(major_segments=144,minor_segments=12,major_radius=R,minor_radius=r,location=pos,rotation=rot)
        o=tag(bpy.context.object,name,m,parent)
        for p in o.data.polygons:p.use_smooth=True
        return o
    def mesh(name,verts,faces,m,parent=None):
        me=bpy.data.meshes.new(name);me.from_pydata(verts,[],faces);me.update()
        o=bpy.data.objects.new(name,me);return tag(o,name,m,parent)
    def dial(name,r_out,r_in,z,count,m,major_every=6,angle0=0):
        verts=[];faces=[]
        for i in range(count):
            a=TAU*i/count+angle0; major=i%major_every==0;inner=r_in if major else r_out-.048;half=.008 if major else .004
            k=len(verts)
            for r,h in [(inner,-half),(r_out,-half),(r_out,half),(inner,half)]:verts.append((r*cos(a)-h*sin(a),r*sin(a)+h*cos(a),z))
            faces.append(tuple(range(k,k+4)))
        return mesh(name,verts,faces,m)
    def render(name):
        s.render.filepath=str(out/name);bpy.ops.render.render(write_still=True)
    bpy.ops.mesh.primitive_plane_add(size=200,location=(0,0,-.015));tag(bpy.context.object,'Seamless slate',floor)
    target=(0,0,1.76)
    def look(o,p):o.rotation_euler=(Vector(p)-o.location).to_track_quat('-Z','Y').to_euler()
    bpy.ops.object.camera_add(location=(5.2,-9.8,5.65));camera=tag(bpy.context.object,'Camera | locked three-quarter');camera.data.type='ORTHO';camera.data.ortho_scale=8.90;look(camera,target);s.camera=camera
    for name,loc,pow,size,col in [('Key | softbox',(-3,-4,7),740,4.5,(1,.93,.82)),('Rim | arctic',(-3.8,2,4.7),720,3.4,(.48,.83,1)),('Edge | tungsten',(3.3,3,5.3),810,3.0,(1,.75,.44)),('Fill | strip',(3,-4,3),300,3.0,(.71,.89,1))]:
        bpy.ops.object.light_add(type='AREA',location=loc);o=tag(bpy.context.object,name);look(o,(0,0,1.5));o.data.energy=pow;o.data.shape='DISK';o.data.size=size;o.data.color=col
    current=body
    for name,r,h,z,m,b in [('Foot / shadow gap',1.48,.14,.065,dark,.04),('Lower case',1.62,.20,.22,coal,.06),('Parting line',1.61,.036,.322,brass,.009),('Bezel',1.55,.16,.406,coal,.04),('Dial plate',1.48,.032,.495,dark,.009),('Rotary deck',1.05,.12,.552,nickel,.024),('Rotary cap',.98,.047,.632,coal,.012),('Socket',.34,.15,.725,brass,.025),('Bearing',.21,.14,.855,dark,.025)]:cyl(name,r,h,z,m,b)
    for r,z,m in [(1.48,.513,edge),(1.13,.513,brass),(.86,.659,brass),(.82,.659,nickel)]:ring('Concentric inlay',r,.012,(0,0,z),m)
    dial('72-division scale',1.45,1.31,.518,72,white)
    for i,letter in enumerate('NESW'):
        a=(1-i)*pi/2
        cu=bpy.data.curves.new('Dial engraving','FONT');cu.body=letter;cu.size=.143;cu.align_x='CENTER';cu.align_y='CENTER'
        o=tag(bpy.data.objects.new(letter,cu),'Compass | '+letter,white);o.location=(1.235*cos(a),1.235*sin(a),.515);o.rotation_euler.z=a-pi/2
    current=active
    rig=tag(bpy.data.objects.new(ROOT,None),ROOT);rig.empty_display_type='ARROWS';rig.empty_display_size=.35
    cyl('Lower pivot',.065,.38,1.08,edge,.011,rig)
    cz=2.33; N=8; verts=[(.075,-.02,-1.19)];faces=[]
    for height,r,twist in [(-.78,.48,-.11),(-.35,.67,.04),(.60,.57,.16),(.85,.39,.30)]:
        for i in range(N):
            a=TAU*i/N+twist;v=r*(1+.055*cos(3*a));verts.append((v*cos(a),v*sin(a)*.87,height+.075*sin(2*a+.7)))
    verts.append((-.11,.075,1.31));tip=len(verts)-1
    for i in range(N):
        j=(i+1)%N;faces.append((0,1+j,1+i));faces.append((tip,1+3*N+i,1+3*N+j))
        for level in range(3):
            k=1+level*N;quad=(k+i,k+j,k+N+j,k+N+i)
            if level==1:faces.extend([(quad[0],quad[1],quad[2]),(quad[0],quad[2],quad[3])])
            else:faces.append(quad)
    gem=mesh('Heliolite | double termination',verts,faces,mineral,rig);gem.location.z=cz
    for p in gem.data.polygons:p.material_index=(0,1,0,2,3,0,3,2,0,1,2)[(p.index*7+p.index//3)%11]
    render('01-core.png')
    current=cage
    # Rotated local rings; a smaller traveller and a bright datum make the rotation unambiguous.
    for label,r,thick,eul,material in [('Meridian',1.54,.048,(radians(74),radians(13),radians(-18)),brass),('Equator',1.27,.040,(radians(26),radians(-18),radians(17)),edge)]:
        M=Euler(eul).to_matrix();ring(label,r,thick,(0,0,cz),material,rig,eul)
        if label=='Meridian':
            offset=M@Vector((0,0,.09)); ring('Meridian | parallel rail',r,.016,(offset.x,offset.y,cz+offset.z),edge,rig,eul)
        for k,a in enumerate(([.8,3.94,5.34] if label=='Meridian' else [2.32,5.46])):
            v=M@Vector((r*cos(a),r*sin(a),0));v.z+=cz
            bpy.ops.mesh.primitive_uv_sphere_add(segments=32,ring_count=16,radius=.105 if k==0 else .073,location=v)
            o=tag(bpy.context.object,label+' | bearing',vermilion if k==0 else nickel,rig)
            for p in o.data.polygons:p.use_smooth=True
    render('02-assembly.png')
    for o,mats in wants.items():
        for i,ma in enumerate(mats):o.data.materials[i]=ma
    bpy.context.preferences.edit.keyframe_new_interpolation_type='LINEAR'
    for f,angle in KEYS:
        rig.rotation_euler.z=radians(angle);rig.keyframe_insert(data_path='rotation_euler',index=2,frame=f,group='Measured spindle rotation');s.timeline_markers.new(str(angle)+' deg',frame=f)
    action=rig.animation_data.action
    action.name='ORRERY / 360-degree linear revolution'
    curve=action.layers[0].strips[0].channelbag(rig.animation_data.action_slot).fcurves[0]
    for key in curve.keyframe_points:key.interpolation='LINEAR'
    curve.update()
    s.frame_start,s.frame_end=1,96;s.frame_set(1)
    render('03-lookdev.png')
    s.render.filepath='//frames/orrery-';s.cycles.device='CPU'
    for ob in bpy.context.selected_objects:ob.select_set(False)
    rig.select_set(True);bpy.context.view_layer.objects.active=rig
    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type=='VIEW_3D':
                v=area.spaces.active;v.region_3d.view_perspective='CAMERA';v.shading.color_type='MATERIAL';v.overlay.show_floor=False;v.overlay.show_extras=False
    bpy.ops.wm.save_as_mainfile(filepath=str(blend),compress=True)


if args.action=='build':build()
elif args.action=='verify':verify()
else:
    if not args.frames:parser.error('frames requires --frames DIRECTORY')
    dest=args.frames.resolve();dest.mkdir(parents=True,exist_ok=True)
    if any(dest.glob('orrery-*.png')):raise RuntimeError('Sequence already exists; use a fresh directory.')
    bpy.ops.wm.open_mainfile(filepath=str(blend));s=bpy.context.scene;device(s)
    s.render.resolution_x,s.render.resolution_y=1280,720;s.cycles.samples=12;s.render.use_persistent_data=True
    s.render.filepath=str(dest/'orrery-');bpy.ops.render.render(animation=True)
