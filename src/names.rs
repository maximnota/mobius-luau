//! Turns the strings scripts use ("space", "cube", "gold"...) into the engine's types.
//! Scripting languages have no Rust enums, so names are the friendliest way in.

use mobius_game_engine::{Key, MaterialPreset, Primitive, Shading, TextAlign, ToneMapping};

/// Lower case, without spaces, dashes or underscores, so "Left Shift", "left_shift" and "LEFTSHIFT" all match.
fn normalise(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A key by name: "a".."z", "0".."9", "f1".."f24", "space", "escape", "left", "leftshift"...
pub fn key(name: &str) -> Result<Key, String> {
    let n = normalise(name);
    let bytes = n.as_bytes();
    if bytes.len() == 1 {
        match bytes[0] {
            c @ b'a'..=b'z' => return Ok(Key(4 + (c - b'a') as i32)),
            b'0' => return Ok(Key::NUM_0),
            c @ b'1'..=b'9' => return Ok(Key(30 + (c - b'1') as i32)),
            _ => {}
        }
    }
    if let Some(number) = n.strip_prefix('f').and_then(|rest| rest.parse::<i32>().ok()) {
        match number {
            1..=12 => return Ok(Key(57 + number)),
            13..=24 => return Ok(Key(91 + number)),
            _ => {}
        }
    }
    let key = match n.as_str() {
        "return" | "enter" => Key::RETURN,
        "escape" | "esc" => Key::ESCAPE,
        "backspace" => Key::BACKSPACE,
        "tab" => Key::TAB,
        "space" => Key::SPACE,
        "minus" => Key::MINUS,
        "equals" => Key::EQUALS,
        "leftbracket" => Key::LEFT_BRACKET,
        "rightbracket" => Key::RIGHT_BRACKET,
        "backslash" => Key::BACKSLASH,
        "semicolon" => Key::SEMICOLON,
        "apostrophe" => Key::APOSTROPHE,
        "grave" => Key::GRAVE,
        "comma" => Key::COMMA,
        "period" => Key::PERIOD,
        "slash" => Key::SLASH,
        "capslock" => Key::CAPS_LOCK,
        "insert" => Key::INSERT,
        "home" => Key::HOME,
        "pageup" => Key::PAGE_UP,
        "delete" => Key::DELETE,
        "end" => Key::END,
        "pagedown" => Key::PAGE_DOWN,
        "right" => Key::RIGHT,
        "left" => Key::LEFT,
        "down" => Key::DOWN,
        "up" => Key::UP,
        "leftctrl" | "ctrl" => Key::LEFT_CTRL,
        "leftshift" | "shift" => Key::LEFT_SHIFT,
        "leftalt" | "alt" => Key::LEFT_ALT,
        "leftgui" | "cmd" | "super" => Key::LEFT_GUI,
        "rightctrl" => Key::RIGHT_CTRL,
        "rightshift" => Key::RIGHT_SHIFT,
        "rightalt" => Key::RIGHT_ALT,
        "rightgui" => Key::RIGHT_GUI,
        _ => return Err(format!("Unknown key {name:?}")),
    };
    Ok(key)
}

pub fn primitive(name: &str) -> Option<Primitive> {
    Some(match normalise(name).as_str() {
        "cube" => Primitive::Cube,
        "plane" => Primitive::Plane,
        "sphere" => Primitive::Sphere,
        "pyramid" => Primitive::Pyramid,
        "circle" => Primitive::Circle,
        "triangle" => Primitive::Triangle,
        "quad" => Primitive::Quad,
        "mobius" => Primitive::Mobius,
        _ => return None,
    })
}

/// "gold", "red_plastic", "WhiteRubber"...
pub fn material_preset(name: &str) -> Result<MaterialPreset, String> {
    let n = normalise(name);
    MaterialPreset::ALL
        .into_iter()
        .find(|preset| format!("{preset:?}").to_lowercase() == n)
        .ok_or_else(|| format!("Unknown material preset {name:?}"))
}

pub fn shading(name: &str) -> Result<Shading, String> {
    match normalise(name).as_str() {
        "phong" => Ok(Shading::Phong),
        "pbr" => Ok(Shading::Pbr),
        "unlit" => Ok(Shading::Unlit),
        _ => Err(format!("Unknown shading {name:?}, use \"phong\", \"pbr\" or \"unlit\"")),
    }
}

pub fn shading_name(shading: Shading) -> &'static str {
    match shading {
        Shading::Phong => "phong",
        Shading::Pbr => "pbr",
        Shading::Unlit => "unlit",
    }
}

pub fn text_align(name: &str) -> Result<TextAlign, String> {
    match normalise(name).as_str() {
        "left" => Ok(TextAlign::Left),
        "center" | "centre" => Ok(TextAlign::Center),
        "right" => Ok(TextAlign::Right),
        _ => Err(format!("Unknown alignment {name:?}, use \"left\", \"center\" or \"right\"")),
    }
}

pub fn text_align_name(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "left",
        TextAlign::Center => "center",
        TextAlign::Right => "right",
    }
}

pub fn tone_mapping(name: &str) -> Result<ToneMapping, String> {
    match normalise(name).as_str() {
        "reinhard" => Ok(ToneMapping::Reinhard),
        "exposure" => Ok(ToneMapping::Exposure),
        "aces" => Ok(ToneMapping::Aces),
        _ => Err(format!("Unknown tone mapping {name:?}, use \"reinhard\", \"exposure\" or \"aces\"")),
    }
}

pub fn tone_mapping_name(tone_mapping: ToneMapping) -> &'static str {
    match tone_mapping {
        ToneMapping::Reinhard => "reinhard",
        ToneMapping::Exposure => "exposure",
        ToneMapping::Aces => "aces",
    }
}

/// Every render setting a script can read or change, so both getters and setters share one list.
pub enum Setting {
    Bool(fn(&mut mobius_game_engine::RenderSettings) -> &mut bool),
    Float(fn(&mut mobius_game_engine::RenderSettings) -> &mut f32),
    Int(fn(&mut mobius_game_engine::RenderSettings) -> &mut u32),
    ToneMapping,
}

pub fn render_setting(name: &str) -> Option<Setting> {
    use Setting::*;
    Some(match name {
        "blinn_phong" => Bool(|r| &mut r.blinn_phong),
        "deferred" => Bool(|r| &mut r.deferred),
        "depth_prepass" => Bool(|r| &mut r.depth_prepass),
        "hdr" => Bool(|r| &mut r.hdr),
        "gamma_correction" => Bool(|r| &mut r.gamma_correction),
        "bloom" => Bool(|r| &mut r.bloom),
        "ssao" => Bool(|r| &mut r.ssao),
        "shadows" => Bool(|r| &mut r.shadows),
        "skybox" => Bool(|r| &mut r.skybox),
        "gpu_timings" => Bool(|r| &mut r.gpu_timings),
        "exposure" => Float(|r| &mut r.exposure),
        "gamma" => Float(|r| &mut r.gamma),
        "bloom_threshold" => Float(|r| &mut r.bloom_threshold),
        "bloom_strength" => Float(|r| &mut r.bloom_strength),
        "ssao_radius" => Float(|r| &mut r.ssao_radius),
        "ssao_bias" => Float(|r| &mut r.ssao_bias),
        "ssao_power" => Float(|r| &mut r.ssao_power),
        "shadow_distance" => Float(|r| &mut r.shadow_distance),
        "shadow_far" => Float(|r| &mut r.shadow_far),
        "skybox_blur" => Float(|r| &mut r.skybox_blur),
        "environment_intensity" => Float(|r| &mut r.environment_intensity),
        "bloom_blur_passes" => Int(|r| &mut r.bloom_blur_passes),
        "ssao_samples" => Int(|r| &mut r.ssao_samples),
        "shadow_map_size" => Int(|r| &mut r.shadow_map_size),
        "point_shadow_size" => Int(|r| &mut r.point_shadow_size),
        "tone_mapping" => ToneMapping,
        _ => return None,
    })
}
