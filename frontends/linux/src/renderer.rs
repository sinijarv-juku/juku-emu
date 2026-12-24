//! OpenGL renderer (spec §7): the passes of
//! frontends/macos/src/Renderer.m and frontends/windows/src/renderer.rs,
//! with the shaders of Shaders.hlsl as build.rs turns them into GLSL.
//!
//! Each draw runs decode (the frame's bytes → the beam canvas), persistence
//! (the beam → the phosphor, ping-pong) and the output pass into the
//! framebuffer GtkGLArea has bound: the CRT picture of the phosphor, or the
//! flat pass of the beam with CRT Effects off. The CRT picture is drawn over
//! the scene round it, which is drawn into two textures only when it
//! changes; the room behind the monitor is drawn into a texture of its own
//! when the Room setting changes.
//!
//! Every function here needs GtkGLArea's context to be current.

use std::ffi::{CStr, c_char};

use juku::Frame;
use juku::crt::*;
use juku::video::RASTER_SIZE;

use crate::gl;

const VS_FULLSCREEN: &str = include_str!(concat!(env!("OUT_DIR"), "/vs_fullscreen.glsl"));
const PS_DECODE: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_decode.glsl"));
const PS_PERSIST: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_persist.glsl"));
const PS_DOWNSAMPLE: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_downsample.glsl"));
const PS_ROOM: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_room.glsl"));
const PS_SCENE: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_scene.glsl"));
const PS_CRT: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_crt.glsl"));
const PS_FLAT: &str = include_str!(concat!(env!("OUT_DIR"), "/ps_flat.glsl"));

/// The number of mip levels of a full chain for the canvas: 9.
const MIPS: i32 = (32 - (CANVAS_WIDTH | CANVAS_HEIGHT).leading_zeros()) as i32;

/// The monitor badge's mip levels: from the core's bitmap down to 32 pixels
/// wide, as small as the badge is drawn.
const BADGE_MIPS: i32 = 5;

/// The scene's textures (ps_scene): its light, and the points of the
/// opening's wall.
const SCENE_FORMATS: [u32; 2] = [gl::RGBA16F, gl::RG16];

// GLSL joins a texture and its sampler in one variable, which SPIRV-Cross
// names after both: SPIRV_Cross_Combinedtex0linearClamp. A texture the
// shader reads by texel, without a sampler, gets the dummy one's name. Each
// pair of them has a texture unit of its own.
const COMBINED: &str = "SPIRV_Cross_Combinedtex";
const SAMPLERS: [&str; 4] = ["linearClamp", "mipClamp", "edgeClamp", "SPIRV_Cross_DummySampler"];
const VIDEO: &str = "video";
const VIDEO_UNIT: u32 = 15;

/// A pass's program, and the texture and the sampler of each unit it reads.
struct Pass {
    program: u32,
    units: Vec<(u32, usize, usize)>, // unit, texture, sampler
}

pub struct Renderer {
    decode: Pass,
    persist: Pass,
    downsample: Pass,
    room_pass: Pass,
    scene_pass: Pass,
    crt: Pass,
    flat: Pass,
    samplers: [u32; SAMPLERS.len()],
    uniforms: u32,
    video: u32, // the buffer of the core's raster
    video_texture: u32,
    framebuffer: u32,
    vertex_array: u32, // empty: the vertex shader makes the triangle
    beam: u32,
    phosphor: [u32; 2],
    current: usize, // the phosphor drawn last
    badge: u32,
    room: u32,
    room_drawn: Option<u32>, // the Room setting `room` holds
    // The scene's textures and their size, and what they hold.
    scene: Option<([u32; 2], (i32, i32))>,
    scene_drawn: Option<CrtUniforms>,
}

/// The size of a snapshot's thumbnail.
pub const THUMBNAIL_WIDTH: i32 = 640;
pub const THUMBNAIL_HEIGHT: i32 = 480;

/// One object from a glGen function.
fn generate(gen_objects: unsafe fn(i32, *mut u32)) -> u32 {
    let mut name = 0;
    unsafe { gen_objects(1, &mut name) };
    name
}

/// A shader's or a program's log, read with `read`.
fn log(object: u32, read: unsafe fn(u32, i32, *mut i32, *mut c_char)) -> String {
    let mut text = vec![0u8; 4096];
    let mut length = 0;
    unsafe { read(object, text.len() as i32, &mut length, text.as_mut_ptr().cast()) };
    String::from_utf8_lossy(&text[..length as usize]).into_owned()
}

fn compile(kind: u32, name: &str, text: &str) -> Result<u32, String> {
    unsafe {
        let shader = gl::create_shader(kind);
        gl::shader_source(shader, 1, &text.as_ptr().cast(), &(text.len() as i32));
        gl::compile_shader(shader);
        let mut compiled = 0;
        gl::get_shader_iv(shader, gl::COMPILE_STATUS, &mut compiled);

        if compiled == 0 { Err(format!("{name}: {}", log(shader, gl::get_shader_info_log))) } else { Ok(shader) }
    }
}

impl Pass {
    /// The pass that draws the fragment shader `text` over its whole target.
    fn new(vertex: u32, name: &str, text: &str) -> Result<Pass, String> {
        unsafe {
            let fragment = compile(gl::FRAGMENT_SHADER, name, text)?;
            let program = gl::create_program();
            gl::attach_shader(program, vertex);
            gl::attach_shader(program, fragment);
            gl::link_program(program);
            gl::delete_shader(fragment);
            let mut linked = 0;
            gl::get_program_iv(program, gl::LINK_STATUS, &mut linked);

            if linked == 0 {
                return Err(format!("{name}: {}", log(program, gl::get_program_info_log)));
            }

            gl::use_program(program);
            let mut count = 0;
            gl::get_program_iv(program, gl::ACTIVE_UNIFORMS, &mut count);
            let mut units = Vec::new();

            for i in 0..count as u32 {
                let mut buffer = [0u8; 128];
                let (mut length, mut size, mut kind) = (0, 0, 0);
                gl::get_active_uniform(program, i, buffer.len() as i32, &mut length, &mut size, &mut kind, buffer.as_mut_ptr().cast());
                let uniform = std::str::from_utf8(&buffer[..length as usize]).unwrap_or("");

                let unit = if uniform == VIDEO {
                    VIDEO_UNIT
                } else if let Some(pair) = uniform.strip_prefix(COMBINED) {
                    let texture = pair.as_bytes().first().map_or(usize::MAX, |c| c.wrapping_sub(b'0') as usize);
                    let sampler = SAMPLERS.iter().position(|s| pair.get(1..) == Some(s));
                    let (0..3, Some(sampler)) = (texture, sampler) else {
                        return Err(format!("{name}: unknown texture {uniform}"));
                    };
                    let unit = (texture * SAMPLERS.len() + sampler) as u32;
                    units.push((unit, texture, sampler));
                    unit
                } else {
                    continue; // a field of the uniform block
                };

                gl::uniform_1i(gl::get_uniform_location(program, buffer.as_ptr().cast()), unit as i32);
            }

            Ok(Pass { program, units })
        }
    }
}

fn create_texture(format: u32, width: i32, height: i32, levels: i32) -> u32 {
    let texture = generate(gl::gen_textures);

    unsafe {
        gl::active_texture(gl::TEXTURE0);
        gl::bind_texture(gl::TEXTURE_2D, texture);
        gl::tex_storage_2d(gl::TEXTURE_2D, levels, format, width, height);
    }

    texture
}

/// The monitor badge's bitmap (`juku::badge`) with mipmaps, each level a
/// 2 × 2 average of the one above.
fn create_badge() -> u32 {
    use juku::badge::{MASK_HEIGHT, MASK_WIDTH, mask};
    let texture = create_texture(gl::R8, MASK_WIDTH as i32, MASK_HEIGHT as i32, BADGE_MIPS);
    let (mut w, mut h, mut bytes) = (MASK_WIDTH, MASK_HEIGHT, mask());

    for level in 0..BADGE_MIPS {
        unsafe {
            gl::pixel_store_i(gl::UNPACK_ALIGNMENT, 1);
            gl::tex_sub_image_2d(gl::TEXTURE_2D, level, 0, 0, w as i32, h as i32, gl::RED, gl::UNSIGNED_BYTE, bytes.as_ptr().cast());
        }

        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let at = |x: usize, y: usize| u32::from(bytes[y.min(h - 1) * w + x.min(w - 1)]);
        let below = (0..nh * nw)
            .map(|i| {
                let (x, y) = (2 * (i % nw), 2 * (i / nw));
                ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8
            })
            .collect();
        (w, h, bytes) = (nw, nh, below);
    }

    texture
}

/// The samplers of SAMPLERS' names, as the root signature of the Windows
/// renderer has them. A border is transparent black by default.
fn create_samplers() -> [u32; SAMPLERS.len()] {
    let kinds = [
        (gl::LINEAR, gl::LINEAR, gl::CLAMP_TO_BORDER),
        (gl::LINEAR_MIPMAP_LINEAR, gl::LINEAR, gl::CLAMP_TO_BORDER),
        (gl::LINEAR_MIPMAP_LINEAR, gl::LINEAR, gl::CLAMP_TO_EDGE),
        (gl::NEAREST, gl::NEAREST, gl::CLAMP_TO_EDGE),
    ];
    kinds.map(|(min, mag, wrap)| {
        let sampler = generate(gl::gen_samplers);

        unsafe {
            gl::sampler_parameter_i(sampler, gl::TEXTURE_MIN_FILTER, min);
            gl::sampler_parameter_i(sampler, gl::TEXTURE_MAG_FILTER, mag);
            gl::sampler_parameter_i(sampler, gl::TEXTURE_WRAP_S, wrap);
            gl::sampler_parameter_i(sampler, gl::TEXTURE_WRAP_T, wrap);
        }

        sampler
    })
}

/// The driver's name and its OpenGL version.
pub fn driver() -> String {
    let text = |what| unsafe {
        let text = gl::get_string(what);
        if text.is_null() { "?".into() } else { CStr::from_ptr(text).to_string_lossy() }
    };
    format!("{}, OpenGL {}", text(gl::RENDERER), text(gl::VERSION))
}

impl Renderer {
    pub fn new() -> Result<Renderer, String> {
        let vertex = compile(gl::VERTEX_SHADER, "vs_fullscreen", VS_FULLSCREEN)?;
        let pass = |name, text| Pass::new(vertex, name, text);
        let canvas = |format, levels| create_texture(format, CANVAS_WIDTH as i32, CANVAS_HEIGHT as i32, levels);

        let video = generate(gl::gen_buffers);
        let video_texture = generate(gl::gen_textures);

        unsafe {
            gl::bind_buffer(gl::TEXTURE_BUFFER, video);
            gl::buffer_data(gl::TEXTURE_BUFFER, RASTER_SIZE as isize, std::ptr::null(), gl::STREAM_DRAW);
            gl::active_texture(gl::TEXTURE0 + VIDEO_UNIT);
            gl::bind_texture(gl::TEXTURE_BUFFER, video_texture);
            gl::tex_buffer(gl::TEXTURE_BUFFER, gl::R8UI, video);
        }

        let renderer = Renderer {
            decode: pass("ps_decode", PS_DECODE)?,
            persist: pass("ps_persist", PS_PERSIST)?,
            downsample: pass("ps_downsample", PS_DOWNSAMPLE)?,
            room_pass: pass("ps_room", PS_ROOM)?,
            scene_pass: pass("ps_scene", PS_SCENE)?,
            crt: pass("ps_crt", PS_CRT)?,
            flat: pass("ps_flat", PS_FLAT)?,
            samplers: create_samplers(),
            uniforms: generate(gl::gen_buffers),
            video,
            video_texture,
            framebuffer: generate(gl::gen_framebuffers),
            vertex_array: generate(gl::gen_vertex_arrays),
            beam: canvas(gl::R16F, 1),
            // Mipmaps: the bezel's wall is lit by wide averages of the face.
            phosphor: [canvas(gl::RG16F, MIPS), canvas(gl::RG16F, MIPS)],
            current: 0,
            badge: create_badge(),
            room: create_texture(gl::RGBA16F, ROOM_TEXTURE_WIDTH as i32, ROOM_TEXTURE_HEIGHT as i32, 1),
            room_drawn: None,
            scene: None,
            scene_drawn: None,
        };

        // Start the phosphor dark.
        for phosphor in renderer.phosphor {
            for level in 0..MIPS {
                renderer.target(&[phosphor], level)?;
                unsafe { gl::clear_buffer_fv(gl::COLOR, 0, [0.0f32; 4].as_ptr()) };
            }
        }

        Ok(renderer)
    }

    /// Makes `level` of `textures` what the next pass draws into.
    fn target(&self, textures: &[u32], level: i32) -> Result<(), String> {
        const ATTACHMENTS: [u32; 2] = [gl::COLOR_ATTACHMENT0, gl::COLOR_ATTACHMENT0 + 1];

        unsafe {
            gl::bind_framebuffer(gl::DRAW_FRAMEBUFFER, self.framebuffer);

            for (i, attachment) in ATTACHMENTS.into_iter().enumerate() {
                let (texture, level) = textures.get(i).map_or((0, 0), |&t| (t, level));
                gl::framebuffer_texture_2d(gl::DRAW_FRAMEBUFFER, attachment, gl::TEXTURE_2D, texture, level);
            }

            gl::draw_buffers(textures.len() as i32, ATTACHMENTS.as_ptr());

            match gl::check_framebuffer_status(gl::DRAW_FRAMEBUFFER) {
                gl::FRAMEBUFFER_COMPLETE => Ok(()),
                status => Err(format!("a texture cannot be drawn into: {status:#x}")),
            }
        }
    }

    /// One full-screen pass of `width` × `height` into the bound
    /// framebuffer, with `textures` as tex0 and on.
    fn pass(&self, pass: &Pass, width: i32, height: i32, textures: &[u32]) {
        unsafe {
            gl::use_program(pass.program);

            for &(unit, texture, sampler) in &pass.units {
                gl::active_texture(gl::TEXTURE0 + unit);
                gl::bind_texture(gl::TEXTURE_2D, textures[texture]);
                gl::bind_sampler(unit, self.samplers[sampler]);
            }

            gl::viewport(0, 0, width, height);
            gl::draw_arrays(gl::TRIANGLES, 0, 3);
        }
    }

    /// The phosphor's mip levels below the first, each drawn from the one
    /// above it, which is all the pass sees of the texture.
    fn draw_mipmaps(&self, phosphor: u32) -> Result<(), String> {
        let levels = |first, last| unsafe {
            gl::active_texture(gl::TEXTURE0);
            gl::bind_texture(gl::TEXTURE_2D, phosphor);
            gl::tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_BASE_LEVEL, first);
            gl::tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAX_LEVEL, last);
        };

        for level in 1..MIPS {
            self.target(&[phosphor], level)?;
            levels(level - 1, level - 1);
            let (w, h) = ((CANVAS_WIDTH >> level).max(1), (CANVAS_HEIGHT >> level).max(1));
            self.pass(&self.downsample, w as i32, h as i32, &[phosphor]);
        }

        levels(0, MIPS - 1);
        Ok(())
    }

    /// The scene's textures for a drawable of `width` × `height`, drawn if
    /// they do not hold what `uniforms` gives.
    fn draw_scene(&mut self, uniforms: &CrtUniforms, width: i32, height: i32) -> Result<[u32; 2], String> {
        if self.scene.is_none_or(|(_, size)| size != (width, height)) {
            if let Some((old, _)) = self.scene.take() {
                unsafe { gl::delete_textures(2, old.as_ptr()) };
            }

            self.scene = Some((SCENE_FORMATS.map(|format| create_texture(format, width, height, 1)), (width, height)));
            self.scene_drawn = None;
        }

        let scene = self.scene.unwrap().0;

        if self.scene_drawn.is_none_or(|drawn| scene_changed(uniforms, &drawn)) {
            if self.room_drawn != Some(uniforms.environment) {
                self.target(&[self.room], 0)?;
                self.pass(&self.room_pass, ROOM_TEXTURE_WIDTH as i32, ROOM_TEXTURE_HEIGHT as i32, &[]);
                self.room_drawn = Some(uniforms.environment);
            }

            self.target(&scene, 0)?;
            self.pass(&self.scene_pass, width, height, &[self.room, self.badge]);
            self.scene_drawn = Some(*uniforms);
        }

        Ok(scene)
    }

    /// Draws `frame` into the framebuffer that is bound, of `width` ×
    /// `height` pixels. `elapsed` is the time in seconds the phosphor has
    /// had to decay since the picture held by the previous draw. `real_size`
    /// is the pixels to a millimeter that draw the monitor as large as it is,
    /// or 0 for the Zoom setting's view.
    pub fn draw(&mut self, frame: &Frame, elapsed: f64, settings: &CrtSettings, real_size: f32, width: i32, height: i32) -> Result<(), String> {
        let uniforms = juku::crt::uniforms(settings, width as f32, height as f32, elapsed, real_size, false);
        self.draw_with(frame, &uniforms, settings.crt_effects, width, height)
    }

    /// The screen as the window shows it, for a snapshot's thumbnail: RGBA
    /// pixels, THUMBNAIL_WIDTH × THUMBNAIL_HEIGHT, with no afterglow. The
    /// scene is drawn again for it and for the window after it, and the
    /// window loses what afterglow it had.
    pub fn thumbnail(&mut self, frame: &Frame, settings: &CrtSettings) -> Result<Vec<u8>, String> {
        let (width, height) = (THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
        let uniforms = juku::crt::uniforms(settings, width as f32, height as f32, f64::MAX, 0.0, true);
        let texture = create_texture(gl::RGBA8, width, height, 1);
        let framebuffer = generate(gl::gen_framebuffers);
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let (mut draws_to, mut reads_from) = (0, 0);

        unsafe {
            gl::get_integer_v(gl::DRAW_FRAMEBUFFER_BINDING, &mut draws_to);
            gl::get_integer_v(gl::READ_FRAMEBUFFER_BINDING, &mut reads_from);
            gl::bind_framebuffer(gl::DRAW_FRAMEBUFFER, framebuffer);
            gl::framebuffer_texture_2d(gl::DRAW_FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, texture, 0);
        }

        let drawn = self.draw_with(frame, &uniforms, settings.crt_effects, width, height);

        unsafe {
            gl::bind_framebuffer(gl::READ_FRAMEBUFFER, framebuffer);
            gl::read_pixels(0, 0, width, height, gl::RGBA, gl::UNSIGNED_BYTE, pixels.as_mut_ptr().cast());
            gl::bind_framebuffer(gl::DRAW_FRAMEBUFFER, draws_to as u32);
            gl::bind_framebuffer(gl::READ_FRAMEBUFFER, reads_from as u32);
            gl::delete_framebuffers(1, &framebuffer);
            gl::delete_textures(1, &texture);
        }

        drawn?;
        // OpenGL gives the bottom row first.
        Ok(pixels.chunks_exact(width as usize * 4).rev().flatten().copied().collect())
    }

    /// Draws `frame` as `uniforms` has it, into the framebuffer that is
    /// bound.
    fn draw_with(&mut self, frame: &Frame, uniforms: &CrtUniforms, crt_effects: bool, width: i32, height: i32) -> Result<(), String> {
        let mut window = 0;

        unsafe {
            gl::get_integer_v(gl::DRAW_FRAMEBUFFER_BINDING, &mut window);

            for state in [gl::BLEND, gl::CULL_FACE, gl::DEPTH_TEST, gl::SCISSOR_TEST, gl::FRAMEBUFFER_SRGB] {
                gl::disable(state);
            }

            gl::bind_vertex_array(self.vertex_array);
            gl::bind_buffer(gl::UNIFORM_BUFFER, self.uniforms);
            gl::buffer_data(gl::UNIFORM_BUFFER, size_of::<CrtUniforms>() as isize, (uniforms as *const CrtUniforms).cast(), gl::STREAM_DRAW);
            gl::bind_buffer_base(gl::UNIFORM_BUFFER, 0, self.uniforms);
            gl::bind_buffer(gl::TEXTURE_BUFFER, self.video);
            gl::buffer_data(gl::TEXTURE_BUFFER, RASTER_SIZE as isize, frame.data.as_ptr().cast(), gl::STREAM_DRAW);
            gl::active_texture(gl::TEXTURE0 + VIDEO_UNIT);
            gl::bind_texture(gl::TEXTURE_BUFFER, self.video_texture);
        }

        let previous = self.phosphor[self.current];
        self.current ^= 1;
        let phosphor = self.phosphor[self.current];
        self.target(&[self.beam], 0)?;
        self.pass(&self.decode, CANVAS_WIDTH as i32, CANVAS_HEIGHT as i32, &[]);
        self.target(&[phosphor], 0)?;
        self.pass(&self.persist, CANVAS_WIDTH as i32, CANVAS_HEIGHT as i32, &[self.beam, previous]);

        let scene = if crt_effects {
            self.draw_mipmaps(phosphor)?;
            Some(self.draw_scene(uniforms, width, height)?)
        } else {
            None
        };

        unsafe { gl::bind_framebuffer(gl::DRAW_FRAMEBUFFER, window as u32) };

        match scene {
            Some([still, wall]) => self.pass(&self.crt, width, height, &[phosphor, still, wall]),
            None => self.pass(&self.flat, width, height, &[self.beam]),
        }

        unsafe { gl::bind_vertex_array(0) };

        match unsafe { gl::get_error() } {
            0 => Ok(()),
            error => Err(format!("OpenGL error {error:#x}")),
        }
    }
}
