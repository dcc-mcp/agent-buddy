"""Build a small rigged character in Blender and save a real UI screenshot.

Usage: blender --window-geometry 0 0 1920 1080 --python blender_capture.py -- <out_dir>
"""
import math
import os
import sys

import bpy

OUT = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else os.getcwd()
os.makedirs(OUT, exist_ok=True)


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()

    # Body: subdivided monkey head on a capsule torso.
    bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.45, depth=1.4, location=(0, 0, 1.3))
    torso = bpy.context.object
    torso.name = "Voxy_Torso"
    bpy.ops.mesh.primitive_monkey_add(size=0.9, location=(0, -0.05, 2.45))
    head = bpy.context.object
    head.name = "Voxy_Head"
    mod = head.modifiers.new("Subsurf", "SUBSURF")
    mod.levels = 2
    for side in (-1, 1):
        bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.14, depth=1.1,
                                            location=(side * 0.85, 0, 1.55),
                                            rotation=(0, math.radians(90), 0))
        bpy.context.object.name = "Voxy_Arm_" + ("L" if side > 0 else "R")
        bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.17, depth=1.0, location=(side * 0.25, 0, 0.3))
        bpy.context.object.name = "Voxy_Leg_" + ("L" if side > 0 else "R")
    bpy.ops.mesh.primitive_plane_add(size=8, location=(0, 0, -0.2))
    bpy.context.object.name = "Ground"

    # Armature: spine chain + arms + legs.
    bpy.ops.object.armature_add(enter_editmode=True, location=(0, 0, 0))
    arm = bpy.context.object
    arm.name = "Voxy_Rig"
    eb = arm.data.edit_bones
    root = eb[0]
    root.name = "hips"
    root.head, root.tail = (0, 0, 0.8), (0, 0, 1.2)
    prev = root
    for i, z in enumerate((1.6, 2.0, 2.9)):
        b = eb.new(["spine", "chest", "head"][i])
        b.head, b.tail, b.parent, b.use_connect = prev.tail, (0, 0, z), prev, True
        prev = b
    chest = eb["chest"]
    for side, tag in ((1, "L"), (-1, "R")):
        up = eb.new("upperarm." + tag)
        up.head, up.tail, up.parent = (side * 0.35, 0, 1.6), (side * 0.85, 0, 1.6), chest
        lo = eb.new("forearm." + tag)
        lo.head, lo.tail, lo.parent, lo.use_connect = up.tail, (side * 1.4, 0, 1.6), up, True
        th = eb.new("thigh." + tag)
        th.head, th.tail, th.parent = (side * 0.25, 0, 0.8), (side * 0.25, 0, 0.3), root
        sh = eb.new("shin." + tag)
        sh.head, sh.tail, sh.parent, sh.use_connect = th.tail, (side * 0.25, 0, -0.2), th, True
    bpy.ops.object.mode_set(mode="OBJECT")
    arm.show_in_front = True
    arm.data.display_type = "OCTAHEDRAL"

    # Skin bind with automatic weights.
    bpy.ops.object.select_all(action="DESELECT")
    for o in bpy.data.objects:
        if o.name.startswith("Voxy_") and o.type == "MESH":
            o.select_set(True)
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.parent_set(type="ARMATURE_AUTO")

    # Pose a wave so the deformation reads in the viewport.
    bpy.ops.object.select_all(action="DESELECT")
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="POSE")
    pb = arm.pose.bones
    pb["upperarm.L"].rotation_mode = "XYZ"
    pb["upperarm.L"].rotation_euler = (0, 0, math.radians(50))
    pb["forearm.L"].rotation_mode = "XYZ"
    pb["forearm.L"].rotation_euler = (0, 0, math.radians(60))
    pb["head"].rotation_mode = "XYZ"
    pb["head"].rotation_euler = (math.radians(8), 0, math.radians(12))
    for p in pb:
        target = p if hasattr(p, "select") else p.bone
        try:
            target.select = p.name == "forearm.L"
        except AttributeError:
            pass
    arm.data.bones.active = arm.data.bones["forearm.L"]
    scene = bpy.context.scene
    scene.frame_end = 120
    for f, ang in ((1, -35), (30, -70), (60, -35), (90, -70), (120, -35)):
        pb["forearm.L"].rotation_euler = (0, 0, math.radians(-ang))
        pb["forearm.L"].keyframe_insert("rotation_euler", frame=f)
    scene.frame_set(42)


def frame_view():
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            if area.type == "VIEW_3D":
                space = area.spaces.active
                space.shading.type = "SOLID"
                space.shading.light = "MATCAP"
                space.overlay.show_bones = True
                r3d = space.region_3d
                r3d.view_perspective = "PERSP"
                r3d.view_location = (0.2, 0, 1.4)
                r3d.view_distance = 6.2
                from mathutils import Euler
                r3d.view_rotation = Euler((math.radians(76), 0, math.radians(32))).to_quaternion()


def capture():
    frame_view()
    win = bpy.context.window_manager.windows[0]
    area = win.screen.areas[0]
    with bpy.context.temp_override(window=win, area=area):
        bpy.ops.wm.redraw_timer(type="DRAW_WIN_SWAP", iterations=2)
        bpy.ops.screen.screenshot(filepath=os.path.join(OUT, "blender_ui.png"))
    print("CAPTURED", os.path.join(OUT, "blender_ui.png"), flush=True)
    def _quit():
        bpy.ops.wm.quit_blender()
        return None
    bpy.app.timers.register(_quit, first_interval=0.5)
    return None


build_scene()
bpy.app.timers.register(lambda: (frame_view(), None)[1], first_interval=1.0)
bpy.app.timers.register(capture, first_interval=5.0)

