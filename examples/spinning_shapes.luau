--!strict
-- A few lit shapes spinning under a sky. Fly around with WASD + mouse, Escape lets go of the mouse.
--   cargo run --release -- examples/spinning_shapes.luau

local engine = mobius.new("Mobius from Luau", 1280, 720, { 0.15, 0.15, 0.2, 1 })
engine.render.hdr = true
engine.render.gamma_correction = true
engine.render.bloom = true
engine.render.shadows = true
engine:set_sky()

engine.camera.position = vector.create(0, 1.5, 6)
engine.camera:look_at(vector.create(0, 0, 0))

local floor = engine:add_object("plane", { color = { 0.6, 0.6, 0.6 }, position = vector.create(0, -1, 0) })
floor.scale = vector.create(20, 1, 20)

local colors = {
	cube = { 1.0, 0.75, 0.3 },
	sphere = { 0.9, 0.9, 0.9 },
	pyramid = { 0.8, 0.1, 0.1 },
	mobius = { 0.3, 0.8, 0.5 },
}
local shapes = {}
for i, shape in { "cube", "sphere", "pyramid", "mobius" } do
	local obj = engine:add_object(shape, { position = vector.create(i * 2 - 5, 0, 0) })
	obj:set_pbr(0.8, 0.3)
	obj.color = colors[shape]
	table.insert(shapes, obj)
end

local sun = engine:add_light("directional", { color = vector.create(3, 2.8, 2.5), direction = vector.create(-0.4, -1, -0.3) })
sun.light_shadows = true

local lamp = engine:add_light("point", { color = vector.create(4, 1, 0.5) })
lamp.light_range = 8

local font = engine:load_font("/System/Library/Fonts/Supplemental/Arial.ttf", 64)
local label = engine:add_text("Space: pause", font, true)
label.size = 0.07
label.position = vector.create(0, -0.9, 0)
label.align = "center"

local paused = false

engine:run(function(dt: number)
	if engine:key_pressed("escape") and not engine.mouse_locked then
		engine:quit()
	end
	if engine:key_pressed("space") then
		paused = not paused
		label.content = if paused then "Space: resume" else "Space: pause"
	end
	engine:fly_camera(dt)
	if paused then
		return
	end
	for i, obj in shapes do
		obj:rotate(vector.create(0, 1, 0), 45 * dt * i)
	end
	local t = engine.time
	lamp.position = vector.create(math.cos(t) * 3, 1.5, math.sin(t) * 3)
end)
