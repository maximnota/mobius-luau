# mobius-luau

[Luau](https://luau.org) scripting for the [Mobius game engine](https://github.com/maximnota/mobius-game-engine). `mobius-luau` is a small program that runs a `.luau` script with a `mobius` global, built with [mlua](https://github.com/mlua-rs/mlua). Luau is compiled in, so there's nothing else to install.

```lua
local engine = mobius.new("Hello", 1280, 720)
local cube = engine:add_object("cube")
engine:run(function(dt)
	cube:rotate(vector.create(0, 1, 0), 90 * dt)
end)
```

## Building and running

The engine comes straight from its GitHub repo (`Cargo.lock` pins the commit; `cargo update -p mobius-game-engine` moves to the latest). Like the engine, the build needs CMake (SDL2 is compiled in statically).

```bash
cargo run --release -- examples/spinning_shapes.luau
```

`target/release/mobius-luau` is a single self-contained binary: copy it anywhere and run `mobius-luau game.luau`. Relative asset paths are looked up from the current folder first.

A script error, including one inside the `run` callback, stops the game and prints the message with a traceback.

## API

3D values are Luau `vector`s (`vector.create(x, y, z)`); a table `{x, y, z}` is accepted too. Colours are tables `{r, g, b}` or `{r, g, b, a}`, quaternions are `{x, y, z, w}`. Names are strings and don't care about case, spaces or underscores. Optional arguments go in an options table.

**`mobius.new(title, width, height, ambient_color)`** returns the engine:

| | |
|---|---|
| `engine:run(function(dt) ... end)` | calls the function every frame until the window closes or `engine:quit()` |
| `engine.time`, `engine.aspect` | |
| `show_fps`, `show_splash`, `ambient_color`, `fog_color`, `fog_density`, `set_background_color(rgb)`, `save_screenshot(path)` | |
| `engine.camera` | `position`, `front`, `yaw`, `pitch`, `fov`, `speed`, `sensitivity`, `orthographic`, `:look_at(target)` |
| `engine.render` | the renderer's switches: `hdr`, `bloom`, `ssao`, `shadows`, `deferred`, `exposure`, `tone_mapping` ("reinhard", "exposure", "aces")… every field of the engine's `RenderSettings` |
| `:key_held(name)`, `:key_pressed(name)` | `"a"`, `"7"`, `"space"`, `"escape"`, `"left_shift"`, `"up"`, `"f5"`… |
| `mouse_delta`, `mouse_clicked`, `mouse_locked`, `:fly_camera(dt)` | |
| `:add_object(shape, { texture, color, position })` | `shape` is `"cube"`, `"sphere"`, `"plane"`, `"pyramid"`, `"circle"`, `"triangle"`, `"quad"`, `"mobius"` or the path of an `.obj` |
| `:add_mesh(vertices, indices, { texture, color })` | vertices are `{ position, normal, {u, v} }` |
| `:add_light(kind, { color, direction, inner_angle, outer_angle })` | `"point"`, `"directional"` or `"spot"` |
| `:load_texture(path)`, `:add_texture_rgba(w, h, bytes_string, pixel_art)`, `white_texture` | |
| `:load_font(path, size)`, `:add_text(content, font, screen)` | |
| `:load_sound(path)`, `:play_sound(sound)`, `:play_music(sound, volume_db)` | |
| `:set_sky({ zenith, horizon, ground, sun_direction, sun_color, sun_size })`, `:load_environment_hdr(path)`, `:clear_environment()` | |

**Objects**: `position`, `rotation`, `scale` (a vector or one number), `:set_euler(degrees)`, `:rotate(axis, degrees)`, `color`, `texture`, `visible`, `cast_shadows`, `light`, `light_range`, `light_shadows`, `light_direction`, and material: `shading`, `:set_pbr(metallic, roughness)`, `:set_material_preset("gold")`, `metallic`, `roughness`, `ao`, `shininess`, `specular`, `emission_strength`, `normal_map`, `specular_map`, `emission_map`.

**Texts**: `content`, `align`, `position`, `size`, `color`, `visible`, `screen`.

Not bound yet: particles, custom shaders, and `require` of other script files.

## How `run` works

The engine's `run` takes a Rust closure and holds the engine mutably for the whole loop. The runner passes Luau the `&mut Engine` each frame's closure receives, so the engine and every handle keep working inside the callback. Calling `run` again from inside the callback is an error.

## Colours

Colours are tables of red, green, blue, alpha from 0 to 1. To use 0-255 numbers or hex codes instead, use `mobius.rgb(255, 128, 0)` or `mobius.hex("#ff8000")`. A hex string also works anywhere a colour is taken: `cube.color = "#ff8000"`.
