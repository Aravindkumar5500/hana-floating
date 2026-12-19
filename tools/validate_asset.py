"""Run with Blender: blender --background --python tools/validate_asset.py"""
import bpy
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PETS_DIR = os.path.join(ROOT, "public", "models", "pets")
PETS = ("mochi", "pip", "pebble", "spark")
REQUIRED_CLIPS = {"Startup", "Idle", "Blink", "Wave", "Thinking", "Speaking", "Drag", "Land"}

for pet_id in PETS:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    glb = os.path.join(PETS_DIR, f"{pet_id}.glb")
    fallback = os.path.join(PETS_DIR, f"{pet_id}-fallback.png")
    assert os.path.isfile(glb), f"[{pet_id}] missing exported GLB: {glb}"
    size = os.path.getsize(glb)
    assert size <= 5 * 1024 * 1024, f"[{pet_id}] GLB exceeds 5 MB: {size}"
    bpy.ops.import_scene.gltf(filepath=glb)
    names = {a.name.split(".")[0].split("_")[0] for a in bpy.data.actions}
    assert REQUIRED_CLIPS <= names, f"[{pet_id}] missing animation clips: {REQUIRED_CLIPS - names} (found {names})"
    tris = sum(len(p.vertices) - 2 for o in bpy.context.scene.objects if o.type == "MESH" for p in o.data.polygons)
    assert tris <= 25000, f"[{pet_id}] model exceeds triangle budget: {tris}"
    assert os.path.isfile(fallback) and os.path.getsize(fallback) > 1000, f"[{pet_id}] missing rendered fallback PNG"
    print(f"Asset OK [{pet_id}]: {tris} triangles, {size} bytes, clips={sorted(REQUIRED_CLIPS)}")
