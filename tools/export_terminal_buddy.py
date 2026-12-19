"""Build the Terminal Buddy Blender source, GLB and transparent fallback render.
Run: blender --background --python tools/export_terminal_buddy.py
"""
import bpy, math, os, json
from mathutils import Vector

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "public", "models")
os.makedirs(OUT, exist_ok=True)
TOKENS = json.load(open(os.path.join(ROOT, "shared", "palette.json"), encoding="utf-8"))
def rgba(hex_color): return tuple(int(hex_color[i:i+2],16)/255 for i in (1,3,5))+(1,)
PALETTE = {"shell": rgba(TOKENS["shell"]), "shell_light": (0.53,0.82,1,1), "screen": rgba(TOKENS["display"]), "screen_lit": rgba(TOKENS["control"]), "accent": rgba(TOKENS["status"]), "seam": (0.12,0.34,0.58,1)}

def material(name, color, metallic=0, rough=.38, emission=0):
    m=bpy.data.materials.new(name); m.diffuse_color=color; m.use_nodes=True
    p=m.node_tree.nodes.get('Principled BSDF'); p.inputs['Base Color'].default_value=color; p.inputs['Metallic'].default_value=metallic; p.inputs['Roughness'].default_value=rough
    if emission: p.inputs['Emission Color'].default_value=color; p.inputs['Emission Strength'].default_value=emission
    return m
M={k:material(k,v, emission=.25 if k=='screen_lit' else 0) for k,v in PALETTE.items()}

def uv(name, loc, scale, mat, seg=16, rings=12):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=seg, ring_count=rings, location=loc); o=bpy.context.object; o.name=name; o.scale=scale; bpy.ops.object.transform_apply(location=False, rotation=False, scale=True); o.data.materials.append(M[mat]); bpy.ops.object.shade_smooth(); return o
def rounded(name, loc, scale, bevel, mat):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc); o=bpy.context.object; o.name=name; o.dimensions=scale; bpy.ops.object.transform_apply(location=False, rotation=False, scale=True); o.data.materials.append(M[mat]); mod=o.modifiers.new('Soft rounded edges','BEVEL'); mod.width=bevel; mod.segments=3; bpy.context.view_layer.objects.active=o; bpy.ops.object.modifier_apply(modifier=mod.name); o.modifiers.new('Weighted soft normals','WEIGHTED_NORMAL'); return o
def text_mesh(body, name, loc, size, mat, extrude=.006):
    bpy.ops.object.text_add(location=loc, rotation=(math.pi/2,0,0)); o=bpy.context.object; o.name=name; o.data.body=body; o.data.size=size; o.data.extrude=extrude; o.data.align_x='CENTER'; bpy.ops.object.convert(target='MESH'); o.data.materials.append(M[mat]); return o

bpy.ops.object.select_all(action='SELECT'); bpy.ops.object.delete(use_global=False)
root=bpy.data.objects.new('BuddyRoot',None); bpy.context.collection.objects.link(root)
parts=[]
def part(o, parent=True):
    if parent: o.parent=root
    parts.append(o); return o
# Compact body and rounded head silhouette, each intentionally low-poly.
part(uv('Torso',(0,0,-.48),(.48,.32,.57),'shell',20,14))
part(uv('Chest status light',(0,-.322,-.45),(.035,.025,.035),'accent',12,8))
part(uv('Head shell',(0,0,.62),(1.05,.52,.86),'shell',24,16))
# Side lobes give the soft cloud-like silhouette from the reference.
part(uv('Left shell lobe',(-.82,0,.44),(.34,.48,.48),'shell_light',16,12)); part(uv('Right shell lobe',(.82,0,.51),(.34,.48,.47),'shell',16,12))
display=part(rounded('Face display',(0,-.478,.57),(1.34,.16,.88),.20,'screen'))
part(text_mesh('>_','Terminal glyph',(0,-.575,.47),.48,'screen_lit',.012))
part(uv('Status jewel',(.40,-.59,.22),(.045,.025,.045),'accent',12,8))
left=part(uv('Left arm',(-.69,0,-.48),(.18,.22,.52),'shell_light',12,10)); left.rotation_euler[1]=-.18
right=part(uv('Right arm',(.69,0,-.48),(.18,.22,.52),'shell_light',12,10)); right.rotation_euler[1]=.18
part(uv('Left foot',(-.31,0,-1.13),(.24,.27,.30),'shell',12,10)); part(uv('Right foot',(.31,0,-1.13),(.24,.27,.30),'shell',12,10))
# A small shell highlight and ear caps keep the model readable with restrained detail.
part(uv('Top shell highlight',(-.44,-.43,1.05),(.21,.035,.055),'shell_light',12,8))

# Keyed object actions are exported as independent glTF animation clips.
def action(name, keys, targets=None):
    bpy.context.scene.frame_set(1)
    selected=targets or [root]
    for ob in selected:
        bpy.ops.object.select_all(action='DESELECT'); ob.select_set(True); bpy.context.view_layer.objects.active=ob
        act=bpy.data.actions.new(name); ob.animation_data_create(); ob.animation_data.action=act
        for key in keys:
            frame,loc,rot=key[:3]
            ob.location=loc; ob.rotation_euler=rot; ob.keyframe_insert(data_path='location',frame=frame,group=name); ob.keyframe_insert(data_path='rotation_euler',frame=frame,group=name)
            if len(key)>3: ob.scale=key[3]; ob.keyframe_insert(data_path='scale',frame=frame,group=name)
        if name in ('Idle','Blink'): act.use_frame_range=True; act.frame_start=1; act.frame_end=30
        track=ob.animation_data.nla_tracks.new(); track.name=name; track.strips.new(name,1,act); ob.animation_data.action=None
    return
action('Startup',[(1,(0,0,-.65),(0,0,0)),(10,(0,0,.10),(0,0,0)),(22,(0,0,0),(0,0,0))])
action('Idle',[(1,(0,0,0),(0,0,-.025)),(15,(0,0,.035),(0,0,.025)),(30,(0,0,0),(0,0,-.025))])
action('Blink',[(1,(0,-.478,.57),(0,0,0),(1,1,1)),(3,(0,-.478,.57),(0,0,0),(1,1,.06)),(6,(0,-.478,.57),(0,0,0),(1,1,1)),(30,(0,-.478,.57),(0,0,0),(1,1,1))],[display])
action('Wave',[(1,(.69,0,-.48),(0,0,.18)),(7,(.69,0,-.48),(-.55,0,.18)),(13,(.69,0,-.48),(.62,0,.18)),(19,(.69,0,-.48),(-.55,0,.18)),(26,(.69,0,-.48),(0,0,.18))],[right])
action('Drag',[(1,(0,0,0),(0,0,0)),(8,(.06,0,.02),(0,0,-.07)),(18,(0,0,0),(0,0,0))])
action('Land',[(1,(0,0,.16),(0,0,0)),(7,(0,0,-.05),(0,0,0)),(14,(0,0,.025),(0,0,0)),(20,(0,0,0),(0,0,0))])

# Save source blend and render a transparent alpha fallback.
scene=bpy.context.scene; scene.render.engine='BLENDER_EEVEE'; scene.render.resolution_x=600; scene.render.resolution_y=680; scene.render.resolution_percentage=100; scene.render.film_transparent=True
scene.world.color=(.04,.07,.12); scene.view_settings.view_transform='Standard'; scene.view_settings.look='Medium High Contrast'; scene.view_settings.exposure=0; scene.view_settings.gamma=1
def area(name, loc, power, size, color):
    d=bpy.data.lights.new(name,'AREA'); d.energy=power; d.shape='DISK'; d.size=size; d.color=color; o=bpy.data.objects.new(name,d); scene.collection.objects.link(o); o.location=loc; o.rotation_euler=(Vector((0,0,0))-o.location).to_track_quat('-Z','Y').to_euler()
area('Key light',(-3,-4,5),520,4,(.72,.88,1)); area('Fill light',(4,-2,1),260,3,(.34,.68,1)); area('Rim light',(0,3,3),420,3,(.28,.72,1))
camd=bpy.data.cameras.new('Fallback Camera'); cam=bpy.data.objects.new('Fallback Camera',camd); scene.collection.objects.link(cam); cam.location=(-2.0,-7,0.55); cam.rotation_euler=(Vector((0,0,.0))-cam.location).to_track_quat('-Z','Y').to_euler(); camd.type='ORTHO'; camd.ortho_scale=3.4; scene.camera=cam
scene.render.image_settings.file_format='PNG'; scene.render.image_settings.color_mode='RGBA'; scene.render.filepath=os.path.join(OUT,'terminal-buddy-fallback.png'); scene.frame_set(1); bpy.ops.render.render(write_still=True)
# Hide lights/camera from glTF export; export all visible character geometry and actions.
bpy.ops.object.select_all(action='DESELECT')
for ob in parts: ob.select_set(True)
bpy.context.view_layer.objects.active=root
root.select_set(True)
os.makedirs(os.path.join(ROOT,'artwork'),exist_ok=True)
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(ROOT,'artwork','terminal-buddy.blend'))
bpy.ops.export_scene.gltf(filepath=os.path.join(OUT,'terminal-buddy.glb'),export_format='GLB',use_selection=True,export_animations=True,export_animation_mode='NLA_TRACKS',export_apply=True,export_yup=True)
print('Exported terminal-buddy.glb; animations:',[a.name for a in bpy.data.actions])
