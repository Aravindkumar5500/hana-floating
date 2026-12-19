"""Build the 4 Terminal Buddy 3D creature mascots (mochi, pip, pebble, spark),
export rigged/animated GLBs and transparent fallback PNGs for Three.js.

Run:
  blender --background --python tools/build_pets.py
"""
import bpy
import json
import math
import os
from mathutils import Vector

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "public", "models", "pets")
ART_DIR = os.path.join(ROOT, "artwork")
os.makedirs(OUT_DIR, exist_ok=True)
os.makedirs(ART_DIR, exist_ok=True)

TOKENS_PATH = os.path.join(ROOT, "shared", "palette.json")
TOKENS = json.load(open(TOKENS_PATH, encoding="utf-8"))


def clear_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for col in (bpy.data.actions, bpy.data.meshes, bpy.data.materials, bpy.data.lights, bpy.data.cameras):
        for item in list(col):
            if item.users == 0:
                col.remove(item)
    # Remove any lingering orphaned actions explicitly so each GLB gets only its own 8 clips.
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act, do_unlink=True)


def make_mat(name, rgba, rough=0.45, metallic=0.0, emission=0.0):
    m = bpy.data.materials.new(name)
    m.diffuse_color = rgba
    if m.node_tree is None:
        m.use_nodes = True
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Roughness"].default_value = rough
        bsdf.inputs["Metallic"].default_value = metallic
        if emission > 0:
            bsdf.inputs["Emission Color"].default_value = rgba
            bsdf.inputs["Emission Strength"].default_value = emission
    return m


def make_pivot(name, loc=(0, 0, 0), parent=None):
    p = bpy.data.objects.new(name, None)
    bpy.context.collection.objects.link(p)
    p.location = loc
    if parent is not None:
        p.parent = parent
    return p


def attach(obj, parent):
    """Attach object to parent preserving local offset relative to parent origin."""
    obj.parent = parent
    obj.matrix_parent_inverse = parent.matrix_world.inverted()
    return obj


def add_sphere(name, loc, scale, mat, parent, seg=22, rings=14, rot=(0, 0, 0)):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=rings, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.scale = scale
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    o.data.materials.append(mat)
    bpy.ops.object.shade_smooth()
    attach(o, parent)
    return o


def add_cone_part(name, loc, radius1, radius2, depth, rot, mat, parent, vertices=18):
    bpy.ops.mesh.primitive_cone_add(vertices=vertices, radius1=radius1, radius2=radius2, depth=depth, location=loc, rotation=rot)
    o = bpy.context.object
    o.name = name
    o.data.materials.append(mat)
    sub = o.modifiers.new("Subsurf", "SUBSURF")
    sub.levels = 1
    sub.render_levels = 1
    bpy.ops.object.modifier_apply(modifier=sub.name)
    bpy.ops.object.shade_smooth()
    attach(o, parent)
    return o


def add_torus(name, loc, major_r, minor_r, rot, mat, parent, maj=28, min_s=12):
    bpy.ops.mesh.primitive_torus_add(
        major_segments=maj, minor_segments=min_s, major_radius=major_r, minor_radius=minor_r, location=loc, rotation=rot
    )
    o = bpy.context.object
    o.name = name
    o.data.materials.append(mat)
    bpy.ops.object.shade_smooth()
    attach(o, parent)
    return o


def add_eyes_and_face(head_pivot, eye_z, iris_rgba, nose_rgba, blush_rgba, beak=False, nose_y_extra=0.0):
    m_sclera = make_mat("Sclera", (0.98, 0.99, 1.0, 1.0), rough=0.14)
    m_iris = make_mat("Iris", iris_rgba, rough=0.12)
    m_pupil = make_mat("Pupil", (0.04, 0.05, 0.08, 1.0), rough=0.08)
    m_shine = make_mat("Shine", (1.0, 1.0, 1.0, 1.0), rough=0.05, emission=2.4)
    m_blush = make_mat("Blush", blush_rgba, rough=0.7)
    m_nose = make_mat("Nose", nose_rgba, rough=0.3)

    eye_pivots = []
    for side in (-1, 1):
        ex = side * 0.27
        ep = make_pivot(f"EyePivot_{'L' if side < 0 else 'R'}", (ex, -0.50, eye_z), head_pivot)
        add_sphere(f"EyeOuter_{side}", (ex, -0.50, eye_z), (0.145, 0.075, 0.165), m_sclera, ep, seg=18, rings=12)
        add_sphere(f"Iris_{side}", (ex * 0.97, -0.535, eye_z), (0.122, 0.068, 0.142), m_iris, ep, seg=18, rings=12)
        add_sphere(f"Pupil_{side}", (ex * 0.95, -0.555, eye_z + 0.005), (0.088, 0.058, 0.105), m_pupil, ep, seg=14, rings=10)
        add_sphere(f"CatchBig_{side}", (ex * 0.95 + 0.032, -0.592, eye_z + 0.045), (0.032, 0.025, 0.035), m_shine, ep, seg=10, rings=8)
        add_sphere(f"CatchSmall_{side}", (ex * 0.95 - 0.028, -0.59, eye_z - 0.038), (0.016, 0.015, 0.018), m_shine, ep, seg=8, rings=6)
        eye_pivots.append(ep)
        add_sphere(f"Blush_{side}", (side * 0.42, -0.45, eye_z - 0.15), (0.10, 0.04, 0.055), m_blush, head_pivot, seg=12, rings=8)

    if beak:
        add_cone_part("Beak", (0, -0.58, eye_z - 0.07), 0.11, 0.02, 0.16, (math.radians(95), 0, 0), m_nose, head_pivot, vertices=16)
    else:
        add_sphere("Nose", (0, -0.59 + nose_y_extra, eye_z - 0.07), (0.055, 0.04, 0.038), m_nose, head_pivot, seg=12, rings=8)
        add_sphere("SmileL", (-0.045, -0.565 + nose_y_extra, eye_z - 0.13), (0.045, 0.03, 0.028), m_pupil, head_pivot, seg=10, rings=6)
        add_sphere("SmileR", (0.045, -0.565 + nose_y_extra, eye_z - 0.13), (0.045, 0.03, 0.028), m_pupil, head_pivot, seg=10, rings=6)
    return eye_pivots


def key_track(ob, clip_name, keys, loop=False):
    """Add an NLA track named clip_name with location/rotation/scale keyframes."""
    if ob.animation_data is None:
        ob.animation_data_create()
    act = bpy.data.actions.new(f"{clip_name}_{ob.name}")
    ob.animation_data.action = act
    base_loc = ob.location.copy()
    base_rot = tuple(ob.rotation_euler)
    base_scale = ob.scale.copy()
    for key in keys:
        frame = key[0]
        dloc = key[1]
        drot = key[2]
        scale = key[3] if len(key) > 3 else (1.0, 1.0, 1.0)
        ob.location = (base_loc.x + dloc[0], base_loc.y + dloc[1], base_loc.z + dloc[2])
        ob.rotation_euler = (base_rot[0] + drot[0], base_rot[1] + drot[1], base_rot[2] + drot[2])
        ob.scale = (base_scale.x * scale[0], base_scale.y * scale[1], base_scale.z * scale[2])
        ob.keyframe_insert(data_path="location", frame=frame, group=clip_name)
        ob.keyframe_insert(data_path="rotation_euler", frame=frame, group=clip_name)
        ob.keyframe_insert(data_path="scale", frame=frame, group=clip_name)
    # Restore rest pose
    ob.location = base_loc
    ob.rotation_euler = base_rot
    ob.scale = base_scale
    if loop:
        act.use_frame_range = True
        act.frame_start = 1
        act.frame_end = keys[-1][0]
    track = ob.animation_data.nla_tracks.new()
    track.name = clip_name
    track.strips.new(clip_name, 1, act)
    ob.animation_data.action = None


def build_animations(root, head, arm_r, tail, eyes, wings=None):
    # 1. Startup: cheerful pop-in bounce
    key_track(root, "Startup", [
        (1, (0, 0, -0.55), (0, 0, -0.10), (0.72, 0.72, 0.72)),
        (10, (0, 0, 0.14), (0, 0, 0.04), (1.06, 1.06, 0.96)),
        (18, (0, 0, -0.04), (0, 0, 0), (0.98, 0.98, 1.03)),
        (24, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
    ])
    # 2. Idle: gentle breathing float + slight head tilt + soft tail wag
    key_track(root, "Idle", [
        (1, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
        (20, (0, 0, 0.05), (0, 0, 0.025), (1.015, 1.015, 0.985)),
        (40, (0, 0, 0), (0, 0, -0.02), (1, 1, 1)),
    ], loop=True)
    key_track(head, "Idle", [
        (1, (0, 0, 0), (0, 0.03, 0)),
        (20, (0, 0, 0.015), (-0.03, -0.035, 0.03)),
        (40, (0, 0, 0), (0, 0.03, 0)),
    ], loop=True)
    if tail is not None:
        key_track(tail, "Idle", [
            (1, (0, 0, 0), (0, 0, -0.18)),
            (20, (0, 0, 0), (0, 0, 0.22)),
            (40, (0, 0, 0), (0, 0, -0.18)),
        ], loop=True)
    if wings:
        for idx, w in enumerate(wings):
            s = -1 if idx == 0 else 1
            key_track(w, "Idle", [
                (1, (0, 0, 0), (0, s * 0.05, 0)),
                (20, (0, 0, 0), (0, s * 0.22, 0)),
                (40, (0, 0, 0), (0, s * 0.05, 0)),
            ], loop=True)

    # 3. Blink: quick vertical eye squash
    for ep in eyes:
        key_track(ep, "Blink", [
            (1, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
            (4, (0, 0, 0), (0, 0, 0), (1.08, 1, 0.08)),
            (8, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
            (12, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
        ])

    # 4. Wave: lively right-arm wave + head tilt + tiny hop
    key_track(arm_r, "Wave", [
        (1, (0, 0, 0), (0, 0, 0)),
        (6, (0, 0, 0.06), (-0.45, 0.65, 0)),
        (12, (0, 0, 0.08), (-0.45, -0.35, 0)),
        (18, (0, 0, 0.08), (-0.45, 0.65, 0)),
        (24, (0, 0, 0.06), (-0.45, -0.35, 0)),
        (30, (0, 0, 0), (0, 0, 0)),
    ])
    key_track(head, "Wave", [
        (1, (0, 0, 0), (0, 0, 0)),
        (8, (0, 0, 0.02), (0, -0.14, 0.06)),
        (22, (0, 0, 0.02), (0, -0.10, -0.05)),
        (30, (0, 0, 0), (0, 0, 0)),
    ])

    # 5. Thinking: curious head tilt + gentle float sway
    key_track(head, "Thinking", [
        (1, (0, 0, 0), (0, 0.16, 0.08)),
        (16, (0, 0, 0.02), (0.04, 0.22, -0.05)),
        (32, (0, 0, 0), (0, 0.16, 0.08)),
    ], loop=True)
    key_track(root, "Thinking", [
        (1, (0, 0, 0), (0, 0, 0.03)),
        (16, (0, 0, 0.04), (0, 0, -0.03)),
        (32, (0, 0, 0), (0, 0, 0.03)),
    ], loop=True)

    # 6. Speaking: energetic rhythmic nod + soft squash-stretch
    key_track(head, "Speaking", [
        (1, (0, 0, 0), (0, 0, 0)),
        (5, (0, 0, 0.025), (-0.09, 0.04, 0)),
        (10, (0, 0, 0), (0.06, -0.04, 0)),
        (15, (0, 0, 0.025), (-0.08, 0.02, 0)),
        (20, (0, 0, 0), (0, 0, 0)),
    ], loop=True)
    key_track(root, "Speaking", [
        (1, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
        (5, (0, 0, 0.035), (0, 0, 0), (1.03, 1.03, 0.97)),
        (10, (0, 0, 0), (0, 0, 0), (0.98, 0.98, 1.03)),
        (15, (0, 0, 0.035), (0, 0, 0), (1.03, 1.03, 0.97)),
        (20, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
    ], loop=True)

    # 7. Drag: surprised tilt + dangling swing
    key_track(root, "Drag", [
        (1, (0, 0, 0), (0.06, -0.10, 0)),
        (10, (0.05, 0, 0.04), (-0.06, 0.12, 0)),
        (20, (0, 0, 0), (0.06, -0.10, 0)),
    ], loop=True)

    # 8. Land: soft landing squash & rebound
    key_track(root, "Land", [
        (1, (0, 0, 0.16), (0, 0, 0), (0.94, 0.94, 1.08)),
        (7, (0, 0, -0.08), (0, 0, 0), (1.10, 1.10, 0.88)),
        (14, (0, 0, 0.03), (0, 0, 0), (0.98, 0.98, 1.03)),
        (20, (0, 0, 0), (0, 0, 0), (1, 1, 1)),
    ])


def setup_studio():
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 512
    scene.render.resolution_y = 540
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    vt_items = [i.identifier for i in scene.view_settings.bl_rna.properties["view_transform"].enum_items]
    scene.view_settings.view_transform = "AgX" if "AgX" in vt_items else "Standard"
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"

    def add_area(name, loc, energy, size, color):
        ld = bpy.data.lights.new(name, "AREA")
        ld.energy = energy
        ld.shape = "DISK"
        ld.size = size
        ld.color = color
        lo = bpy.data.objects.new(name, ld)
        scene.collection.objects.link(lo)
        lo.location = loc
        lo.rotation_euler = (Vector((0, 0, 0.15)) - lo.location).to_track_quat("-Z", "Y").to_euler()

    add_area("Key", (-2.6, -3.4, 3.2), 260, 3.2, (1.0, 0.96, 0.92))
    add_area("Fill", (2.8, -2.5, 1.4), 110, 3.0, (0.70, 0.88, 1.0))
    add_area("Rim", (0.4, 2.8, 2.6), 240, 2.8, (0.55, 0.90, 1.0))

    cam_data = bpy.data.cameras.new("Cam")
    cam_data.lens = 45
    cam = bpy.data.objects.new("Cam", cam_data)
    scene.collection.objects.link(cam)
    cam.location = (-1.15, -4.45, 0.48)
    cam.rotation_euler = (Vector((0, 0, 0.12)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam
    return scene


def build_mochi():
    root = make_pivot("BuddyRoot", (0, 0, 0))
    head = make_pivot("HeadPivot", (0, 0, 0.20), root)
    arm_r = make_pivot("ArmRPivot", (0.40, -0.04, -0.22), root)
    tail = make_pivot("TailPivot", (-0.30, 0.22, -0.52), root)

    m_blue = make_mat("CatBlue", (0.37, 0.48, 0.62, 1.0), rough=0.58)
    m_cream = make_mat("CatCream", (0.95, 0.93, 0.89, 1.0), rough=0.6)
    m_ear_in = make_mat("CatEarIn", (0.90, 0.64, 0.67, 1.0), rough=0.55)
    m_band = make_mat("TechWhite", (0.90, 0.94, 0.98, 1.0), rough=0.25, metallic=0.15)
    m_led = make_mat("CyanLED", (0.25, 0.92, 0.90, 1.0), rough=0.15, emission=2.6)

    add_sphere("Torso", (0, 0.04, -0.34), (0.45, 0.37, 0.46), m_blue, root)
    add_sphere("Belly", (0, -0.22, -0.36), (0.30, 0.22, 0.35), m_cream, root)
    add_torus("Collar", (0, 0.02, 0.05), 0.34, 0.035, (0, 0, 0), m_band, root)
    add_torus("CollarLED", (0, 0.02, 0.05), 0.365, 0.012, (0, 0, 0), m_led, root)
    for side in (-1, 1):
        add_sphere(f"Foot_{side}", (side * 0.20, -0.04, -0.78), (0.15, 0.19, 0.11), m_cream, root, seg=14, rings=10)
    add_sphere("ArmL", (-0.48, -0.04, -0.28), (0.13, 0.13, 0.24), m_blue, root, seg=14, rings=10, rot=(0, -0.45, 0))
    add_sphere("ArmR", (0.50, -0.08, -0.18), (0.13, 0.13, 0.24), m_blue, arm_r, seg=14, rings=10, rot=(-0.25, 0.72, 0))
    add_sphere("PawR", (0.60, -0.14, -0.06), (0.10, 0.10, 0.10), m_cream, arm_r, seg=12, rings=8)

    add_sphere("Head", (0, 0, 0.56), (0.68, 0.58, 0.57), m_blue, head)
    add_sphere("MuzzleMask", (0, -0.34, 0.40), (0.42, 0.27, 0.24), m_cream, head)
    for side in (-1, 1):
        add_cone_part(f"Ear_{side}", (side * 0.43, 0.02, 1.08), 0.26, 0.05, 0.46, (0.04, side * 0.40, 0), m_blue, head)
        add_cone_part(f"EarIn_{side}", (side * 0.42, -0.10, 1.05), 0.14, 0.025, 0.29, (0.08, side * 0.40, 0), m_ear_in, head)
        add_sphere(f"EarCup_{side}", (side * 0.67, 0.0, 0.56), (0.09, 0.17, 0.17), m_band, head, seg=14, rings=10)
        add_torus(f"EarLED_{side}", (side * 0.74, 0.0, 0.56), 0.11, 0.018, (0, math.pi / 2, 0), m_led, head, maj=22, min_s=8)
    # Upper-arc headphone band (avoid bottom half peeking under chin)
    hb = add_torus("Headband", (0, 0.0, 0.56), 0.67, 0.045, (math.pi / 2, 0, 0), m_band, head, maj=32, min_s=10)
    bpy.ops.object.mode_set(mode="EDIT")
    import bmesh
    bm = bmesh.from_edit_mesh(hb.data)
    for v in list(bm.verts):
        if v.co.y < -0.02:
            bm.verts.remove(v)
    bmesh.update_edit_mesh(hb.data)
    bpy.ops.object.mode_set(mode="OBJECT")

    for i in range(10):
        t = i / 9
        add_sphere(f"Tail_{i}", (-0.34 - t * 0.30, 0.22 + t * 0.12, -0.54 + (t ** 1.5) * 0.52), (0.095, 0.095, 0.095), m_cream if i >= 8 else m_blue, tail, seg=10, rings=8)

    eyes = add_eyes_and_face(head, 0.54, (0.52, 0.30, 0.07, 1.0), (0.94, 0.58, 0.60, 1.0), (0.96, 0.66, 0.68, 1.0), nose_y_extra=-0.04)
    build_animations(root, head, arm_r, tail, eyes)
    return root


def build_pip():
    root = make_pivot("BuddyRoot", (0, 0, 0))
    head = make_pivot("HeadPivot", (0, 0, 0.20), root)
    arm_r = make_pivot("ArmRPivot", (0.38, -0.04, -0.24), root)
    tail = make_pivot("TailPivot", (-0.28, 0.30, -0.45), root)

    m_amber = make_mat("FoxAmber", (0.90, 0.42, 0.14, 1.0), rough=0.55)
    m_cream = make_mat("FoxCream", (0.98, 0.93, 0.84, 1.0), rough=0.58)
    m_dark = make_mat("FoxDark", (0.16, 0.12, 0.11, 1.0), rough=0.6)
    m_teal = make_mat("FoxScarf", (0.18, 0.78, 0.74, 1.0), rough=0.45)

    add_sphere("Torso", (0, 0.04, -0.32), (0.40, 0.35, 0.44), m_amber, root)
    add_sphere("ChestFluff", (0, -0.24, -0.26), (0.26, 0.20, 0.30), m_cream, root)
    add_torus("Scarf", (0, 0.02, 0.05), 0.33, 0.075, (0, 0, 0), m_teal, root)
    for side in (-1, 1):
        add_sphere(f"Foot_{side}", (side * 0.19, -0.06, -0.75), (0.13, 0.17, 0.10), m_dark, root, seg=14, rings=10)
    add_sphere("ArmL", (-0.42, -0.06, -0.24), (0.11, 0.11, 0.22), m_amber, root, seg=14, rings=10, rot=(-0.2, -0.45, 0))
    add_sphere("ArmR", (0.42, -0.06, -0.24), (0.11, 0.11, 0.22), m_amber, arm_r, seg=14, rings=10, rot=(-0.2, 0.45, 0))

    add_sphere("Head", (0, 0, 0.56), (0.66, 0.55, 0.52), m_amber, head)
    add_sphere("CheekL", (-0.28, -0.22, 0.40), (0.36, 0.28, 0.22), m_cream, head)
    add_sphere("CheekR", (0.28, -0.22, 0.40), (0.36, 0.28, 0.22), m_cream, head)
    add_sphere("Snout", (0, -0.46, 0.42), (0.20, 0.20, 0.15), m_cream, head)
    for side in (-1, 1):
        add_cone_part(f"Ear_{side}", (side * 0.42, 0.02, 1.08), 0.21, 0.03, 0.52, (0.05, side * 0.38, 0), m_amber, head)
        add_cone_part(f"EarTip_{side}", (side * 0.49, 0.01, 1.24), 0.08, 0.02, 0.16, (0.05, side * 0.38, 0), m_dark, head)
        add_cone_part(f"EarIn_{side}", (side * 0.41, -0.05, 1.04), 0.11, 0.02, 0.30, (0.08, side * 0.38, 0), m_cream, head)

    add_sphere("TailBase", (-0.34, 0.35, -0.38), (0.26, 0.30, 0.26), m_amber, tail, rot=(0.4, -0.5, 0))
    add_sphere("TailTip", (-0.52, 0.48, -0.18), (0.20, 0.22, 0.22), m_cream, tail)

    eyes = add_eyes_and_face(head, 0.54, (0.18, 0.56, 0.52, 1.0), (0.14, 0.11, 0.12, 1.0), (0.95, 0.55, 0.52, 1.0), nose_y_extra=-0.06)
    build_animations(root, head, arm_r, tail, eyes)
    return root


def build_pebble():
    root = make_pivot("BuddyRoot", (0, 0, 0))
    head = make_pivot("HeadPivot", (0, 0, 0.16), root)
    arm_r = make_pivot("ArmRPivot", (0.56, -0.04, 0.05), root)

    m_navy = make_mat("PenNavy", (0.18, 0.26, 0.38, 1.0), rough=0.5)
    m_snow = make_mat("PenSnow", (0.96, 0.98, 1.0, 1.0), rough=0.52)
    m_beak = make_mat("PenBeak", (0.96, 0.62, 0.15, 1.0), rough=0.35)
    m_mint = make_mat("PenGlasses", (0.26, 0.86, 0.78, 1.0), rough=0.22, metallic=0.2)

    add_sphere("Body", (0, 0, 0.04), (0.64, 0.58, 0.78), m_navy, root)
    add_sphere("Belly", (0, -0.25, -0.06), (0.48, 0.39, 0.60), m_snow, root)
    add_torus("Scarf", (0, 0, 0.10), 0.52, 0.07, (0, 0, 0), m_mint, root)
    for side in (-1, 1):
        add_sphere(f"Foot_{side}", (side * 0.24, -0.14, -0.74), (0.18, 0.24, 0.09), m_beak, root, seg=14, rings=10)
    add_sphere("FlipperL", (-0.62, -0.04, -0.05), (0.13, 0.22, 0.34), m_navy, root, seg=14, rings=10, rot=(0, -0.35, 0))
    add_sphere("FlipperR", (0.62, -0.04, -0.05), (0.13, 0.22, 0.34), m_navy, arm_r, seg=14, rings=10, rot=(0, 0.75, 0))

    for side in (-1, 1):
        add_sphere(f"FaceMask_{side}", (side * 0.18, -0.33, 0.42), (0.23, 0.21, 0.23), m_snow, head)
        add_torus(f"GlassRim_{side}", (side * 0.26, -0.57, 0.44), 0.17, 0.024, (math.pi / 2, 0, 0), m_mint, head, maj=24, min_s=8)
    add_sphere("GlassBridge", (0, -0.59, 0.45), (0.10, 0.025, 0.025), m_mint, head, seg=10, rings=8)

    eyes = add_eyes_and_face(head, 0.44, (0.14, 0.30, 0.55, 1.0), (0.96, 0.62, 0.15, 1.0), (0.98, 0.62, 0.65, 1.0), beak=True)
    build_animations(root, head, arm_r, None, eyes)
    return root


def build_spark():
    root = make_pivot("BuddyRoot", (0, 0, 0))
    head = make_pivot("HeadPivot", (0, 0, 0.18), root)
    arm_r = make_pivot("ArmRPivot", (0.40, -0.04, -0.22), root)
    tail = make_pivot("TailPivot", (-0.24, 0.30, -0.52), root)
    wing_l = make_pivot("WingLPivot", (-0.30, 0.28, -0.14), root)
    wing_r = make_pivot("WingRPivot", (0.30, 0.28, -0.14), root)

    m_teal = make_mat("DragTeal", (0.16, 0.68, 0.62, 1.0), rough=0.42)
    m_cream = make_mat("DragCream", (0.97, 0.92, 0.78, 1.0), rough=0.55)
    m_gold = make_mat("DragGold", (0.96, 0.76, 0.30, 1.0), rough=0.35)
    m_wing = make_mat("DragWing", (0.28, 0.85, 0.78, 1.0), rough=0.4, emission=0.25)

    add_sphere("Torso", (0, 0.04, -0.32), (0.44, 0.38, 0.46), m_teal, root)
    add_sphere("Belly", (0, -0.25, -0.34), (0.30, 0.22, 0.36), m_cream, root)
    for side in (-1, 1):
        add_sphere(f"Foot_{side}", (side * 0.22, -0.06, -0.76), (0.16, 0.20, 0.11), m_teal, root, seg=14, rings=10)
    add_sphere("ArmL", (-0.45, -0.06, -0.22), (0.12, 0.12, 0.22), m_teal, root, seg=14, rings=10, rot=(-0.3, -0.5, 0))
    add_sphere("ArmR", (0.45, -0.06, -0.22), (0.12, 0.12, 0.22), m_teal, arm_r, seg=14, rings=10, rot=(-0.3, 0.5, 0))
    add_sphere("WingL", (-0.46, 0.32, -0.14), (0.28, 0.06, 0.32), m_wing, wing_l, seg=14, rings=10, rot=(0.2, -0.6, -0.3))
    add_sphere("WingR", (0.46, 0.32, -0.14), (0.28, 0.06, 0.32), m_wing, wing_r, seg=14, rings=10, rot=(0.2, 0.6, 0.3))

    add_sphere("Head", (0, 0, 0.54), (0.64, 0.55, 0.52), m_teal, head)
    add_sphere("Snout", (0, -0.44, 0.40), (0.34, 0.22, 0.20), m_teal, head)
    for side in (-1, 1):
        add_cone_part(f"Horn_{side}", (side * 0.30, 0.06, 1.04), 0.13, 0.035, 0.38, (-0.15, side * 0.35, 0), m_gold, head)
    for i in range(4):
        add_cone_part(f"Spine_{i}", (0, 0.34 + i * 0.08, 0.22 - i * 0.24), 0.08, 0.015, 0.16, (-1.1, 0, 0), m_gold, root)
    for i in range(6):
        t = i / 5
        add_sphere(f"Tail_{i}", (-0.28 - t * 0.38, 0.34 + t * 0.14, -0.55 + (t ** 1.4) * 0.28), (0.13 - t * 0.04, 0.13 - t * 0.04, 0.13 - t * 0.04), m_teal, tail, seg=10, rings=8)

    eyes = add_eyes_and_face(head, 0.53, (0.94, 0.62, 0.14, 1.0), (0.10, 0.42, 0.38, 1.0), (0.96, 0.60, 0.60, 1.0))
    build_animations(root, head, arm_r, tail, eyes, wings=[wing_l, wing_r])
    return root


BUILDERS = {
    "mochi": build_mochi,
    "pip": build_pip,
    "pebble": build_pebble,
    "spark": build_spark,
}

for pet_id, builder in BUILDERS.items():
    clear_scene()
    scene = setup_studio()
    root = builder()
    scene.frame_set(1)
    png_path = os.path.join(OUT_DIR, f"{pet_id}-fallback.png")
    scene.render.filepath = png_path
    bpy.ops.render.render(write_still=True)

    # Save editable blend source for Mochi as primary artwork reference
    if pet_id == "mochi":
        bpy.ops.wm.save_as_mainfile(filepath=os.path.join(ART_DIR, "terminal-buddy.blend"))

    # Select root hierarchy only (exclude camera/lights)
    bpy.ops.object.select_all(action="DESELECT")
    for obj in bpy.context.scene.objects:
        if obj.type in ("MESH", "EMPTY"):
            obj.select_set(True)
    bpy.context.view_layer.objects.active = root

    glb_path = os.path.join(OUT_DIR, f"{pet_id}.glb")
    bpy.ops.export_scene.gltf(
        filepath=glb_path,
        export_format="GLB",
        use_selection=True,
        export_animations=True,
        export_animation_mode="NLA_TRACKS",
        export_apply=True,
        export_yup=True,
    )
    print(f"Exported {pet_id}: glb={os.path.getsize(glb_path)}B png={os.path.getsize(png_path)}B clips={sorted({a.name.split('_')[0] for a in bpy.data.actions})}")
