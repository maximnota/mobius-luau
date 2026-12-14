//! Runs a Luau game script with the Mobius engine:  `mobius-luau game.luau`
//!
//! ```lua
//! local engine = mobius.new("Hello", 1280, 720)
//! local cube = engine:add_object("cube")
//! engine:run(function(dt) cube:rotate(vector.create(0, 1, 0), 90 * dt) end)
//! ```
//!
//! 3D values are Luau `vector`s (a table {x, y, z} works too), colours and quaternions are
//! tables of numbers. Handles (objects, texts, the camera) keep a reference to their engine,
//! so setting their fields changes the engine straight away.

mod names;

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use glam::{EulerRot, Quat, Vec3, Vec4};
use mlua::{FromLua, Function, IntoLua, Lua, MetaMethod, Table, UserData, UserDataFields, UserDataMethods, Value};
use mobius_game_engine as w;

type LuaResult<T> = mlua::Result<T>;

fn fail(e: impl Into<String>) -> mlua::Error {
    mlua::Error::runtime(e.into())
}

// ---------------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------------

/// A 3D value: a Luau vector, or a table {x, y, z} / {x = .., y = .., z = ..}.
#[derive(Clone, Copy)]
struct V3(Vec3);

impl FromLua for V3 {
    fn from_lua(value: Value, _: &Lua) -> LuaResult<Self> {
        match value {
            Value::Vector(v) => Ok(V3(Vec3::new(v.x(), v.y(), v.z()))),
            Value::Table(t) => {
                let get = |i: usize, key: &str| -> LuaResult<f32> {
                    t.get::<Option<f32>>(i)?.or(t.get::<Option<f32>>(key)?).ok_or_else(|| fail(format!("The vector table has no {key}")))
                };
                Ok(V3(Vec3::new(get(1, "x")?, get(2, "y")?, get(3, "z")?)))
            }
            other => Err(fail(format!("Expected a vector, got {}", other.type_name()))),
        }
    }
}

impl IntoLua for V3 {
    fn into_lua(self, _: &Lua) -> LuaResult<Value> {
        Ok(Value::Vector(mlua::Vector::new(self.0.x, self.0.y, self.0.z)))
    }
}

/// Four numbers as a table {a, b, c, d}; a colour may leave out alpha, and a vector works for rgb.
#[derive(Clone, Copy)]
struct V4(Vec4);

impl FromLua for V4 {
    fn from_lua(value: Value, lua: &Lua) -> LuaResult<Self> {
        match value {
            Value::Table(ref t) if t.raw_len() >= 3 => {
                let n = |i: usize| t.get::<f32>(i);
                let w = t.get::<Option<f32>>(4)?.unwrap_or(1.0);
                Ok(V4(Vec4::new(n(1)?, n(2)?, n(3)?, w)))
            }
            Value::String(ref code) => {
                let code = code.to_str()?.to_string();
                parse_hex(&code).map(V4).ok_or_else(|| fail(format!("{code:?} isn't a colour code; use one like \"#ff8000\"")))
            }
            Value::Vector(_) | Value::Table(_) => Ok(V4(V3::from_lua(value, lua)?.0.extend(1.0))),
            other => Err(fail(format!("Expected a table of 3 or 4 numbers, got {}", other.type_name()))),
        }
    }
}

/// "#ff8000", "ff8000cc" or "#f80" as a 0-1 colour.
fn parse_hex(code: &str) -> Option<Vec4> {
    let code = code.trim().trim_start_matches('#');
    let digits: Vec<u8> = code.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let bytes: Vec<u8> = match digits.len() {
        3 | 4 => digits.iter().map(|d| d * 17).collect(),
        6 | 8 => digits.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
        _ => return None,
    };
    Some(Vec4::new(bytes[0] as f32, bytes[1] as f32, bytes[2] as f32, *bytes.get(3).unwrap_or(&255) as f32) / 255.0)
}

impl IntoLua for V4 {
    fn into_lua(self, lua: &Lua) -> LuaResult<Value> {
        lua.create_sequence_from(self.0.to_array())?.into_lua(lua)
    }
}

// ---------------------------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------------------------

/// The engine plus how to reach it: `owned` normally, or `frame` (the `&mut Engine` that
/// `run` hands its closure) while a frame's Luau callback is running.
struct Cell {
    owned: NonNull<w::Engine>,
    frame: *mut w::Engine,
    in_run: bool,
}

impl Drop for Cell {
    fn drop(&mut self) {
        // Safety: `owned` came from Box::leak in `mobius.new` and is freed only here.
        drop(unsafe { Box::from_raw(self.owned.as_ptr()) });
    }
}

#[derive(Clone)]
struct Engine(Rc<RefCell<Cell>>);

impl Engine {
    fn with<R>(&self, f: impl FnOnce(&mut w::Engine) -> R) -> R {
        let mut cell = self.0.borrow_mut();
        // Safety: outside `run` nothing else touches `owned`; inside it `frame` is the reference
        // this frame's closure got, which Rust isn't using while Luau runs.
        let engine = unsafe { if cell.frame.is_null() { cell.owned.as_mut() } else { &mut *cell.frame } };
        f(engine)
    }

    fn run(&self, update: Function) -> LuaResult<()> {
        let owned = {
            let mut cell = self.0.borrow_mut();
            if cell.in_run {
                return Err(fail("engine:run is already running"));
            }
            cell.in_run = true;
            cell.owned
        };
        let mut error = None;
        // Safety: see `with`. `in_run` stops a second run on the same engine.
        unsafe {
            (*owned.as_ptr()).run(|engine, dt| {
                self.0.borrow_mut().frame = engine;
                let result = update.call::<()>(dt);
                self.0.borrow_mut().frame = std::ptr::null_mut();
                if let Err(e) = result {
                    error = Some(e);
                    engine.quit();
                }
            });
        }
        self.0.borrow_mut().in_run = false;
        error.map_or(Ok(()), Err)
    }

    fn object(&self, id: w::ObjectId) -> Object {
        Object { engine: self.clone(), id }
    }
}

/// Reads an optional field from an options table.
fn opt<T: FromLua>(options: &Option<Table>, key: &str) -> LuaResult<Option<T>> {
    match options {
        Some(t) => t.get(key),
        None => Ok(None),
    }
}

impl UserData for Engine {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("time", |_, e| Ok(e.with(|e| e.time())));
        fields.add_field_method_get("aspect", |_, e| Ok(e.with(|e| e.aspect())));

        fields.add_field_method_get("show_fps", |_, e| Ok(e.with(|e| e.show_fps)));
        fields.add_field_method_set("show_fps", |_, e, v: bool| Ok(e.with(|e| e.show_fps = v)));
        fields.add_field_method_get("show_splash", |_, e| Ok(e.with(|e| e.show_splash)));
        fields.add_field_method_set("show_splash", |_, e, v: bool| Ok(e.with(|e| e.show_splash = v)));
        fields.add_field_method_get("ambient_color", |_, e| Ok(V4(e.with(|e| e.ambient_color))));
        fields.add_field_method_set("ambient_color", |_, e, v: V4| Ok(e.with(|e| e.ambient_color = v.0)));
        fields.add_field_method_get("fog_color", |_, e| Ok(V3(e.with(|e| e.fog_color))));
        fields.add_field_method_set("fog_color", |_, e, v: V3| Ok(e.with(|e| e.fog_color = v.0)));
        fields.add_field_method_get("fog_density", |_, e| Ok(e.with(|e| e.fog_density)));
        fields.add_field_method_set("fog_density", |_, e, v: f32| Ok(e.with(|e| e.fog_density = v)));

        fields.add_field_method_get("camera", |_, e| Ok(Camera(e.clone())));
        fields.add_field_method_get("render", |_, e| Ok(RenderSettings(e.clone())));

        fields.add_field_method_get("mouse_delta", |lua, e| {
            let d = e.with(|e| e.mouse_delta());
            lua.create_sequence_from([d.x, d.y])
        });
        fields.add_field_method_get("mouse_clicked", |_, e| Ok(e.with(|e| e.mouse_clicked())));
        fields.add_field_method_get("mouse_locked", |_, e| Ok(e.with(|e| e.mouse_locked())));
        fields.add_field_method_set("mouse_locked", |_, e, v: bool| Ok(e.with(|e| e.set_mouse_locked(v))));

        fields.add_field_method_get("white_texture", |_, e| Ok(Texture(e.with(|e| e.white_texture()))));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("run", |_, e, update: Function| e.run(update));
        methods.add_method("quit", |_, e, ()| Ok(e.with(|e| e.quit())));
        methods.add_method("set_background_color", |_, e, c: V3| Ok(e.with(|e| e.set_background_color(c.0.x, c.0.y, c.0.z))));
        methods.add_method("save_screenshot", |_, e, path: String| Ok(e.with(|e| e.save_screenshot(&path))));

        // --- input ---
        methods.add_method("key_held", |_, e, key: String| {
            let key = names::key(&key).map_err(fail)?;
            Ok(e.with(|e| e.key_held(key)))
        });
        methods.add_method("key_pressed", |_, e, key: String| {
            let key = names::key(&key).map_err(fail)?;
            Ok(e.with(|e| e.key_pressed(key)))
        });
        methods.add_method("fly_camera", |_, e, dt: f32| Ok(e.with(|e| e.fly_camera(dt))));

        // --- textures ---
        methods.add_method("load_texture", |_, e, path: String| {
            Ok(Texture(e.with(|e| e.load_texture(&path)).map_err(fail)?))
        });
        methods.add_method("add_texture_rgba", |_, e, (width, height, pixels, pixel_art): (u32, u32, mlua::LuaString, Option<bool>)| {
            let pixels = pixels.as_bytes();
            if pixels.len() != (width * height * 4) as usize {
                return Err(fail(format!("Expected {} bytes of RGBA, got {}", width * height * 4, pixels.len())));
            }
            let id = e.with(|e| e.add_texture_rgba(width, height, &pixels, pixel_art.unwrap_or(false))).map_err(fail)?;
            Ok(Texture(id))
        });

        // --- objects ---
        // engine:add_object("cube" or "model.obj", { texture = t, color = {r, g, b, a}, position = vector.create(...) })
        methods.add_method("add_object", |_, e, (shape, options): (String, Option<Table>)| {
            let texture: Option<Texture> = opt(&options, "texture")?;
            let color: Option<V4> = opt(&options, "color")?;
            let position: Option<V3> = opt(&options, "position")?;
            let id = e.with(|engine| {
                let texture = texture.map_or(engine.white_texture(), |t| t.0);
                let color = color.map(|c| c.0);
                let id = match names::primitive(&shape) {
                    Some(primitive) => engine.add_object(primitive, texture, color),
                    None => engine.add_object(shape.as_str(), texture, color),
                }?;
                if let Some(position) = position {
                    engine.object(id).transform.position = position.0;
                }
                Ok::<_, String>(id)
            });
            Ok(e.object(id.map_err(fail)?))
        });

        // engine:add_mesh({ {position, normal, {u, v}}, ... }, {0, 1, 2, ...}, options)
        methods.add_method("add_mesh", |_, e, (vertex_list, indices, options): (Vec<Table>, Vec<u32>, Option<Table>)| {
            let mut vertices = Vec::with_capacity(vertex_list.len());
            for v in vertex_list {
                let (p, n, uv): (V3, V3, Table) = (v.get(1)?, v.get(2)?, v.get(3)?);
                let uv = [uv.get::<f32>(1)?, uv.get::<f32>(2)?];
                vertices.push(w::Vertex::new(p.0.to_array(), n.0.to_array(), uv));
            }
            if let Some(bad) = indices.iter().find(|&&i| i as usize >= vertices.len()) {
                return Err(fail(format!("Index {bad} is past the {} vertices", vertices.len())));
            }
            let texture: Option<Texture> = opt(&options, "texture")?;
            let color: Option<V4> = opt(&options, "color")?;
            let id = e.with(|engine| {
                let texture = texture.map_or(engine.white_texture(), |t| t.0);
                engine.add_object((vertices, indices), texture, color.map(|c| c.0))
            });
            Ok(e.object(id.map_err(fail)?))
        });

        // engine:add_light("point" | "directional" | "spot", { color = .., direction = .., inner_angle = .., outer_angle = .. })
        methods.add_method("add_light", |_, e, (kind, options): (String, Option<Table>)| {
            let color: Option<V3> = opt(&options, "color")?;
            let direction: Option<V3> = opt(&options, "direction")?;
            let direction = || direction.map(|d| d.0).ok_or_else(|| fail(format!("A {kind} light needs a direction")));
            let kind = match kind.as_str() {
                "point" => w::LightKind::Point,
                "directional" => w::LightKind::Directional { direction: direction()? },
                "spot" => w::LightKind::Spot {
                    direction: direction()?,
                    inner_angle: opt(&options, "inner_angle")?.unwrap_or(12.5),
                    outer_angle: opt(&options, "outer_angle")?.unwrap_or(17.5),
                },
                _ => return Err(fail(format!("Unknown light kind {kind:?}, use \"point\", \"directional\" or \"spot\""))),
            };
            let color = color.map_or(Vec3::ONE, |c| c.0);
            let id = e.with(|e| e.add_light(kind, color)).map_err(fail)?;
            Ok(e.object(id))
        });

        // --- text ---
        methods.add_method("load_font", |_, e, (path, size): (String, f32)| {
            Ok(Font(e.with(|e| e.load_font(&path, size)).map_err(fail)?))
        });
        methods.add_method("add_text", |_, e, (content, font, screen): (String, Font, Option<bool>)| {
            let id = e.with(|engine| {
                let id = engine.add_text(&content, font.0)?;
                engine.text(id).screen = screen.unwrap_or(false);
                Ok::<_, String>(id)
            });
            Ok(Text { engine: e.clone(), id: id.map_err(fail)? })
        });

        // --- sound ---
        methods.add_method("load_sound", |_, e, path: String| {
            Ok(Sound(e.with(|e| e.load_sound(&path)).map_err(fail)?))
        });
        methods.add_method("play_sound", |_, e, sound: Sound| Ok(e.with(|e| e.play_sound(sound.0))));
        methods.add_method("play_music", |_, e, (sound, volume_db): (Sound, Option<f32>)| {
            Ok(e.with(|e| e.play_music(sound.0, volume_db.unwrap_or(0.0))))
        });

        // --- environment ---
        // engine:set_sky({ zenith = .., horizon = .., ground = .., sun_direction = .., sun_color = .., sun_size = .. })
        methods.add_method("set_sky", |_, e, options: Option<Table>| {
            let d = w::Sky::default();
            let v = |key: &str, default: Vec3| -> LuaResult<Vec3> { Ok(opt::<V3>(&options, key)?.map_or(default, |v| v.0)) };
            let sky = w::Sky {
                zenith: v("zenith", d.zenith)?,
                horizon: v("horizon", d.horizon)?,
                ground: v("ground", d.ground)?,
                sun_direction: v("sun_direction", d.sun_direction)?,
                sun_color: v("sun_color", d.sun_color)?,
                sun_size: opt(&options, "sun_size")?.unwrap_or(d.sun_size),
            };
            e.with(|e| e.set_environment_sky(sky)).map_err(fail)
        });
        methods.add_method("load_environment_hdr", |_, e, path: String| e.with(|e| e.load_environment_hdr(&path)).map_err(fail));
        methods.add_method("clear_environment", |_, e, ()| Ok(e.with(|e| e.clear_environment())));
    }
}

// ---------------------------------------------------------------------------------------------
// Plain handles
// ---------------------------------------------------------------------------------------------

macro_rules! id_handle {
    ($name:ident, $id:ty) => {
        #[derive(Clone, Copy)]
        struct $name($id);

        impl UserData for $name {
            fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
                methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("{:?}", this.0)));
                methods.add_meta_method(MetaMethod::Eq, |_, this, other: $name| Ok(this.0 == other.0));
            }
        }

        impl FromLua for $name {
            fn from_lua(value: Value, _: &Lua) -> LuaResult<Self> {
                match value {
                    Value::UserData(ud) => Ok(*ud.borrow::<$name>()?),
                    other => Err(fail(format!(concat!("Expected a ", stringify!($name), ", got {}"), other.type_name()))),
                }
            }
        }
    };
}

id_handle!(Texture, w::TextureId);
id_handle!(Font, w::FontId);
id_handle!(Sound, w::SoundId);

// ---------------------------------------------------------------------------------------------
// Object
// ---------------------------------------------------------------------------------------------

struct Object {
    engine: Engine,
    id: w::ObjectId,
}

impl Object {
    fn with<R>(&self, f: impl FnOnce(&mut w::Object) -> R) -> R {
        self.engine.with(|e| f(e.object(self.id)))
    }
}

/// A get/set pair for a field of an object, text or camera.
macro_rules! field {
    ($fields:ident, $name:literal, $ty:ty, |$o:ident| $get:expr, |$s:ident, $v:ident| $set:expr) => {
        $fields.add_field_method_get($name, |_, this| Ok(this.with(|$o| $get)));
        $fields.add_field_method_set($name, |_, this, $v: $ty| {
            this.with(|$s| $set);
            Ok(())
        });
    };
}

impl UserData for Object {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        field!(fields, "position", V3, |o| V3(o.transform.position), |o, v| o.transform.position = v.0);
        field!(fields, "color", V4, |o| V4(o.color), |o, v| o.color = v.0);
        field!(fields, "texture", Texture, |o| Texture(o.texture), |o, v| o.texture = v.0);
        field!(fields, "visible", bool, |o| o.visible, |o, v| o.visible = v);
        field!(fields, "cast_shadows", bool, |o| o.cast_shadows, |o, v| o.cast_shadows = v);
        field!(fields, "light", bool, |o| o.light, |o, v| o.light = v);
        field!(fields, "light_range", f32, |o| o.light_range, |o, v| o.light_range = v);
        field!(fields, "light_shadows", bool, |o| o.light_shadows, |o, v| o.light_shadows = v);
        field!(fields, "metallic", f32, |o| o.material.metallic, |o, v| o.material.metallic = v);
        field!(fields, "roughness", f32, |o| o.material.roughness, |o, v| o.material.roughness = v);
        field!(fields, "ao", f32, |o| o.material.ao, |o, v| o.material.ao = v);
        field!(fields, "shininess", f32, |o| o.material.shininess, |o, v| o.material.shininess = v);
        field!(fields, "specular", V3, |o| V3(o.material.specular), |o, v| o.material.specular = v.0);
        field!(fields, "emission_strength", f32, |o| o.material.emission_strength, |o, v| o.material.emission_strength = v);
        field!(fields, "normal_map", Option<Texture>, |o| o.material.normal_map.map(Texture), |o, v| o.material.normal_map = v.map(|t| t.0));
        field!(fields, "specular_map", Option<Texture>, |o| o.material.specular_map.map(Texture), |o, v| o.material.specular_map = v.map(|t| t.0));
        field!(fields, "emission_map", Option<Texture>, |o| o.material.emission_map.map(Texture), |o, v| o.material.emission_map = v.map(|t| t.0));

        // a quaternion {x, y, z, w}
        fields.add_field_method_get("rotation", |_, o| Ok(V4(Vec4::from(o.with(|o| o.transform.rotation)))));
        fields.add_field_method_set("rotation", |_, o, q: V4| {
            o.with(|o| o.transform.rotation = Quat::from_vec4(q.0).normalize());
            Ok(())
        });

        // a vector, or one number to scale evenly
        fields.add_field_method_get("scale", |_, o| Ok(V3(o.with(|o| o.transform.scale))));
        fields.add_field_method_set("scale", |lua, o, v: Value| {
            let scale = match v {
                Value::Number(n) => Vec3::splat(n as f32),
                Value::Integer(n) => Vec3::splat(n as f32),
                other => V3::from_lua(other, lua)?.0,
            };
            o.with(|o| o.transform.scale = scale);
            Ok(())
        });

        // "phong", "pbr" or "unlit"
        fields.add_field_method_get("shading", |_, o| Ok(names::shading_name(o.with(|o| o.material.shading))));
        fields.add_field_method_set("shading", |_, o, v: String| {
            let shading = names::shading(&v).map_err(fail)?;
            o.with(|o| o.material.shading = shading);
            Ok(())
        });

        // nil for point lights
        fields.add_field_method_get("light_direction", |_, o| {
            Ok(o.with(|o| match o.light_kind {
                w::LightKind::Point => None,
                w::LightKind::Directional { direction } | w::LightKind::Spot { direction, .. } => Some(V3(direction)),
            }))
        });
        fields.add_field_method_set("light_direction", |_, o, v: V3| {
            o.with(|o| match &mut o.light_kind {
                w::LightKind::Point => Err(fail("Point lights have no direction")),
                w::LightKind::Directional { direction } | w::LightKind::Spot { direction, .. } => {
                    *direction = v.0;
                    Ok(())
                }
            })
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, o, ()| Ok(format!("{:?}", o.id)));

        // angles in degrees, applied X then Y then Z
        methods.add_method("set_euler", |_, o, d: V3| {
            let d = d.0;
            o.with(|o| o.transform.rotation = Quat::from_euler(EulerRot::XYZ, d.x.to_radians(), d.y.to_radians(), d.z.to_radians()));
            Ok(())
        });
        // turns `degrees` further around a world-space axis
        methods.add_method("rotate", |_, o, (axis, degrees): (V3, f32)| {
            let axis = axis.0.try_normalize().ok_or_else(|| fail("The axis can't be (0, 0, 0)"))?;
            o.with(|o| o.transform.rotation = (Quat::from_axis_angle(axis, degrees.to_radians()) * o.transform.rotation).normalize());
            Ok(())
        });
        methods.add_method("set_pbr", |_, o, (metallic, roughness): (f32, f32)| {
            o.with(|o| o.material = w::Material::pbr(metallic, roughness));
            Ok(())
        });
        methods.add_method("set_material_preset", |_, o, preset: String| {
            let preset = names::material_preset(&preset).map_err(fail)?;
            o.with(|o| o.set_material_preset(preset));
            Ok(())
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------------------------

struct Text {
    engine: Engine,
    id: w::TextId,
}

impl Text {
    fn with<R>(&self, f: impl FnOnce(&mut w::Text) -> R) -> R {
        self.engine.with(|e| f(e.text(self.id)))
    }
}

impl UserData for Text {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        field!(fields, "position", V3, |t| V3(t.transform.position), |t, v| t.transform.position = v.0);
        field!(fields, "size", f32, |t| t.transform.scale.y, |t, v| t.transform.scale = Vec3::splat(v));
        field!(fields, "color", V4, |t| V4(t.color), |t, v| t.color = v.0);
        field!(fields, "visible", bool, |t| t.visible, |t, v| t.visible = v);
        field!(fields, "screen", bool, |t| t.screen, |t, v| t.screen = v);

        fields.add_field_method_get("content", |_, t| Ok(t.with(|t| t.content().to_string())));
        fields.add_field_method_set("content", |_, t, v: String| t.engine.with(|e| e.set_text(t.id, &v)).map_err(fail));
        fields.add_field_method_get("align", |_, t| Ok(names::text_align_name(t.with(|t| t.align()))));
        fields.add_field_method_set("align", |_, t, v: String| {
            let align = names::text_align(&v).map_err(fail)?;
            t.engine.with(|e| e.set_text_align(t.id, align)).map_err(fail)
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Camera
// ---------------------------------------------------------------------------------------------

struct Camera(Engine);

impl Camera {
    fn with<R>(&self, f: impl FnOnce(&mut w::Camera) -> R) -> R {
        self.0.with(|e| f(&mut e.camera))
    }
}

impl UserData for Camera {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        field!(fields, "position", V3, |c| V3(c.position), |c, v| c.position = v.0);
        field!(fields, "fov", f32, |c| c.fov, |c, v| c.fov = v);
        field!(fields, "speed", f32, |c| c.speed, |c, v| c.speed = v);
        field!(fields, "sensitivity", f32, |c| c.sensitivity, |c, v| c.sensitivity = v);
        field!(fields, "orthographic", Option<f32>, |c| c.orthographic, |c, v| c.orthographic = v);
        field!(fields, "yaw", f32, |c| c.yaw, |c, v| {
            c.yaw = v;
            c.update_front()
        });
        field!(fields, "pitch", f32, |c| c.pitch, |c, v| {
            c.pitch = v.clamp(-89.0, 89.0);
            c.update_front()
        });
        fields.add_field_method_get("front", |_, c| Ok(V3(c.with(|c| c.front))));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("look_at", |_, c, target: V3| {
            c.with(|c| {
                let Some(front) = (target.0 - c.position).try_normalize() else { return };
                c.pitch = front.y.asin().to_degrees().clamp(-89.0, 89.0);
                c.yaw = front.z.atan2(front.x).to_degrees();
                c.update_front();
            });
            Ok(())
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Render settings
// ---------------------------------------------------------------------------------------------

/// engine.render.bloom = true, engine.render.exposure = 1.5 ...
struct RenderSettings(Engine);

impl UserData for RenderSettings {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, r, name: String| {
            let setting = names::render_setting(&name).ok_or_else(|| fail(format!("No render setting {name:?}")))?;
            r.0.with(|e| {
                let r = &mut e.render;
                match setting {
                    names::Setting::Bool(field) => (*field(r)).into_lua(lua),
                    names::Setting::Float(field) => (*field(r)).into_lua(lua),
                    names::Setting::Int(field) => (*field(r)).into_lua(lua),
                    names::Setting::ToneMapping => names::tone_mapping_name(r.tone_mapping).into_lua(lua),
                }
            })
        });
        methods.add_meta_method(MetaMethod::NewIndex, |lua, r, (name, v): (String, Value)| {
            let setting = names::render_setting(&name).ok_or_else(|| fail(format!("No render setting {name:?}")))?;
            match setting {
                names::Setting::Bool(field) => {
                    let v = bool::from_lua(v, lua)?;
                    r.0.with(|e| *field(&mut e.render) = v);
                }
                names::Setting::Float(field) => {
                    let v = f32::from_lua(v, lua)?;
                    r.0.with(|e| *field(&mut e.render) = v);
                }
                names::Setting::Int(field) => {
                    let v = u32::from_lua(v, lua)?;
                    r.0.with(|e| *field(&mut e.render) = v);
                }
                names::Setting::ToneMapping => {
                    let v = names::tone_mapping(&String::from_lua(v, lua)?).map_err(fail)?;
                    r.0.with(|e| e.render.tone_mapping = v);
                }
            }
            Ok(())
        });
    }
}

// ---------------------------------------------------------------------------------------------
// The runner
// ---------------------------------------------------------------------------------------------

/// The `mobius` global scripts see.
fn mobius_module(lua: &Lua) -> LuaResult<Table> {
    let mobius = lua.create_table()?;
    // mobius.new(title, width, height, ambient_color)
    mobius.set(
        "new",
        lua.create_function(|_, (title, width, height, ambient): (Option<String>, Option<i32>, Option<i32>, Option<V4>)| {
            let ambient = ambient.map_or(Vec4::new(0.2, 0.2, 0.2, 1.0), |a| a.0);
            let engine = w::Engine::new(title.as_deref().unwrap_or("Mobius"), width.unwrap_or(1280), height.unwrap_or(720), ambient).map_err(fail)?;
            Ok(Engine(Rc::new(RefCell::new(Cell {
                owned: NonNull::from(Box::leak(Box::new(engine))),
                frame: std::ptr::null_mut(),
                in_run: false,
            }))))
        })?,
    )?;
    // colours from 0-255 numbers or hex codes: mobius.rgb(255, 128, 0) / mobius.hex("#ff8000")
    // (anywhere a colour is taken, a hex code string works too)
    mobius.set("rgb", lua.create_function(|_, (r, g, b, a): (f32, f32, f32, Option<f32>)| Ok(V4(Vec4::new(r, g, b, a.unwrap_or(255.0)) / 255.0)))?)?;
    mobius.set("hex", lua.create_function(|_, code: String| parse_hex(&code).map(V4).ok_or_else(|| fail(format!("{code:?} isn't a colour code; use one like \"#ff8000\""))))?)?;
    mobius.set("version", env!("CARGO_PKG_VERSION"))?;
    Ok(mobius)
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: mobius-luau <script.luau>");
        std::process::exit(2);
    };
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(e) => {
            eprintln!("Couldn't read {path}: {e}");
            std::process::exit(1);
        }
    };

    let lua = Lua::new();
    let result = mobius_module(&lua)
        .and_then(|mobius| lua.globals().set("mobius", mobius))
        .and_then(|()| lua.load(&source).set_name(format!("@{path}")).exec());
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
