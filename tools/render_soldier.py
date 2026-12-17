"""Renders the placeholder soldier atlas: 8 facings across, 8 poses down.

Run from the project root:
    blender --background --factory-startup --python tools/render_soldier.py -- assets/sprites/soldier.png

The team colour is added in the shader, so cloth is rendered light grey.
"""
import math
import os
import sys
import tempfile

import bpy
import numpy as np

CELL = 128
SPAN = 2.4  # metres covered by one cell
POSES = ["idle", "walk0", "walk1", "walk2", "walk3", "fire", "prone", "dead"]
OUT = os.path.abspath(sys.argv[sys.argv.index("--") + 1])

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def material(name, rgb):
    m = bpy.data.materials.new(name)
    m.diffuse_color = (*rgb, 1)
    m.use_nodes = True
    bsdf = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = (*rgb, 1)
    bsdf.inputs["Roughness"].default_value = 0.9
    return m


CLOTH = material("cloth", (0.62, 0.62, 0.62))
VEST = material("vest", (0.36, 0.36, 0.36))
SKIN = material("skin", (0.55, 0.36, 0.26))
GEAR = material("gear", (0.05, 0.05, 0.05))

root = bpy.data.objects.new("root", None)
scene.collection.objects.link(root)
body = bpy.data.objects.new("body", None)
scene.collection.objects.link(body)
body.parent = root


def box(name, size, at, mat, pivot=None):
    """A box whose origin is at `pivot` (its joint), so limbs swing from the right place."""
    pivot = pivot or at
    bpy.ops.mesh.primitive_cube_add(size=1)
    o = bpy.context.object
    o.name = name
    for v in o.data.vertices:
        v.co = [v.co[i] * size[i] + at[i] - pivot[i] for i in range(3)]
    o.location = pivot
    o.data.materials.append(mat)
    o.parent = body
    return o


# Faces +Y, Z up, 1.8 m tall.
box("torso", (0.44, 0.26, 0.58), (0, 0, 1.15), VEST)
box("pack", (0.34, 0.18, 0.42), (0, -0.2, 1.2), CLOTH)
box("hips", (0.38, 0.24, 0.2), (0, 0, 0.82), CLOTH)
box("head", (0.2, 0.22, 0.24), (0, 0.02, 1.57), SKIN)
box("helmet", (0.28, 0.31, 0.17), (0, 0, 1.71), CLOTH)
leg_l = box("leg_l", (0.16, 0.18, 0.8), (-0.11, 0, 0.4), CLOTH, (-0.11, 0, 0.8))
leg_r = box("leg_r", (0.16, 0.18, 0.8), (0.11, 0, 0.4), CLOTH, (0.11, 0, 0.8))
arm_l = box("arm_l", (0.13, 0.5, 0.13), (-0.2, 0.28, 1.22), CLOTH, (-0.26, 0, 1.32))
arm_r = box("arm_r", (0.13, 0.4, 0.13), (0.24, 0.2, 1.2), CLOTH, (0.26, 0, 1.32))
rifle = box("rifle", (0.06, 0.95, 0.1), (0.08, 0.5, 1.28), GEAR)


def pose(name):
    body.location = (0, 0, 0)
    body.rotation_euler = (0, 0, 0)
    rifle.location = (0.08, 0.5, 1.28)
    rifle.hide_render = name == "dead"
    for o in (leg_l, leg_r, arm_l, arm_r, rifle):
        o.rotation_euler = (0, 0, 0)
    if name.startswith("walk"):
        swing = math.sin(int(name[4]) * math.pi / 2 + 0.4) * 0.6
        leg_l.rotation_euler.x = swing
        leg_r.rotation_euler.x = -swing
        body.rotation_euler.x = -0.12
        rifle.rotation_euler.x = -0.35
    elif name == "fire":
        leg_l.rotation_euler.x = 0.45
        leg_r.rotation_euler.x = -0.45
        body.rotation_euler.x = -0.1
        body.location.z = -0.07
    elif name == "prone":
        body.rotation_euler.x = -math.pi / 2 + 0.08
        body.location = (0, -0.85, 0.16)
        arm_l.rotation_euler.x = arm_r.rotation_euler.x = 1.5
        rifle.rotation_euler.x = math.pi / 2
        rifle.location = (0.08, -0.06, 1.75)
    elif name == "dead":
        body.rotation_euler = (math.pi / 2, 0, 0.5)
        body.location = (0, 0.8, 0.16)
        arm_l.rotation_euler.z = 0.9
        leg_r.rotation_euler.y = 0.4


cam_data = bpy.data.cameras.new("cam")
cam_data.type = "ORTHO"
cam_data.ortho_scale = SPAN
cam = bpy.data.objects.new("cam", cam_data)
scene.collection.objects.link(cam)
scene.camera = cam
# Seen from slightly above. The feet sit 0.2 m above the bottom edge of the cell.
tilt = math.radians(18)
centre_z = SPAN / 2 - 0.2
cam.location = (0, 10 * math.cos(tilt), centre_z + 10 * math.sin(tilt))
cam.rotation_euler = (math.pi / 2 - tilt, 0, math.pi)

sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
sun.data.energy = 3.0
sun.rotation_euler = (math.radians(40), math.radians(15), math.radians(200))
scene.collection.objects.link(sun)
world = bpy.data.worlds.new("world")
scene.world = world
world.use_nodes = True
background = next((n for n in world.node_tree.nodes if n.type == "BACKGROUND"), None)
if background:
    background.inputs[0].default_value = (0.5, 0.55, 0.65, 1)

scene.render.engine = "CYCLES"
scene.cycles.samples = 24
scene.cycles.use_denoising = False
scene.render.resolution_x = scene.render.resolution_y = CELL
scene.render.film_transparent = True
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.view_settings.view_transform = "Standard"

atlas = np.zeros((CELL * len(POSES), CELL * 8, 4), dtype=np.float32)
tmp = os.path.join(tempfile.mkdtemp(), "cell.png")
for row, name in enumerate(POSES):
    pose(name)
    for col in range(8):
        # Column 0 faces the camera; each column turns the soldier 45 degrees counter-clockwise seen from above.
        root.rotation_euler.z = col * math.pi / 4
        scene.render.filepath = tmp
        bpy.ops.render.render(write_still=True)
        img = bpy.data.images.load(tmp)
        px = np.array(img.pixels[:], dtype=np.float32).reshape(CELL, CELL, 4)
        bpy.data.images.remove(img)
        y = (len(POSES) - 1 - row) * CELL  # Blender images start at the bottom
        atlas[y : y + CELL, col * CELL : (col + 1) * CELL] = px

os.makedirs(os.path.dirname(OUT), exist_ok=True)
out = bpy.data.images.new("atlas", CELL * 8, CELL * len(POSES), alpha=True)
out.pixels = atlas.ravel()
out.filepath_raw = OUT
out.file_format = "PNG"
out.save()
print("wrote", OUT)
