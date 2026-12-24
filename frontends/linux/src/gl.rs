//! The OpenGL functions and constants the renderer uses, called through
//! libepoxy, which GTK itself uses: each `epoxy_gl*` is a pointer that finds
//! the function in the current context when it is first called.

use std::ffi::{c_char, c_void};

macro_rules! functions {
    ($($symbol:literal $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {
        mod pointers {
            use super::*;

            #[link(name = "epoxy")]
            unsafe extern "C" {
                // Mutable: epoxy replaces a pointer when it has found the function.
                $(#[link_name = $symbol] pub static mut $name: unsafe extern "C" fn($($ty),*) $(-> $ret)?;)*
            }
        }

        $(pub unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
            unsafe { (pointers::$name)($($arg),*) }
        })*
    };
}

functions! {
    "epoxy_glActiveTexture" active_texture(unit: u32);
    "epoxy_glAttachShader" attach_shader(program: u32, shader: u32);
    "epoxy_glBindBuffer" bind_buffer(target: u32, buffer: u32);
    "epoxy_glBindBufferBase" bind_buffer_base(target: u32, index: u32, buffer: u32);
    "epoxy_glBindFramebuffer" bind_framebuffer(target: u32, framebuffer: u32);
    "epoxy_glBindSampler" bind_sampler(unit: u32, sampler: u32);
    "epoxy_glBindTexture" bind_texture(target: u32, texture: u32);
    "epoxy_glBindVertexArray" bind_vertex_array(array: u32);
    "epoxy_glBufferData" buffer_data(target: u32, size: isize, data: *const c_void, usage: u32);
    "epoxy_glCheckFramebufferStatus" check_framebuffer_status(target: u32) -> u32;
    "epoxy_glClearBufferfv" clear_buffer_fv(buffer: u32, index: i32, value: *const f32);
    "epoxy_glCompileShader" compile_shader(shader: u32);
    "epoxy_glCreateProgram" create_program() -> u32;
    "epoxy_glCreateShader" create_shader(kind: u32) -> u32;
    "epoxy_glDeleteFramebuffers" delete_framebuffers(n: i32, framebuffers: *const u32);
    "epoxy_glDeleteShader" delete_shader(shader: u32);
    "epoxy_glDeleteTextures" delete_textures(n: i32, textures: *const u32);
    "epoxy_glDisable" disable(what: u32);
    "epoxy_glDrawArrays" draw_arrays(mode: u32, first: i32, count: i32);
    "epoxy_glDrawBuffers" draw_buffers(n: i32, buffers: *const u32);
    "epoxy_glFramebufferTexture2D" framebuffer_texture_2d(target: u32, attachment: u32, kind: u32, texture: u32, level: i32);
    "epoxy_glGenBuffers" gen_buffers(n: i32, buffers: *mut u32);
    "epoxy_glGenFramebuffers" gen_framebuffers(n: i32, framebuffers: *mut u32);
    "epoxy_glGenSamplers" gen_samplers(n: i32, samplers: *mut u32);
    "epoxy_glGenTextures" gen_textures(n: i32, textures: *mut u32);
    "epoxy_glGenVertexArrays" gen_vertex_arrays(n: i32, arrays: *mut u32);
    "epoxy_glGetActiveUniform" get_active_uniform(program: u32, index: u32, size: i32, length: *mut i32, count: *mut i32, kind: *mut u32, name: *mut c_char);
    "epoxy_glGetError" get_error() -> u32;
    "epoxy_glGetIntegerv" get_integer_v(what: u32, value: *mut i32);
    "epoxy_glGetProgramInfoLog" get_program_info_log(program: u32, size: i32, length: *mut i32, log: *mut c_char);
    "epoxy_glGetProgramiv" get_program_iv(program: u32, what: u32, value: *mut i32);
    "epoxy_glGetShaderInfoLog" get_shader_info_log(shader: u32, size: i32, length: *mut i32, log: *mut c_char);
    "epoxy_glGetShaderiv" get_shader_iv(shader: u32, what: u32, value: *mut i32);
    "epoxy_glGetString" get_string(what: u32) -> *const c_char;
    "epoxy_glGetUniformLocation" get_uniform_location(program: u32, name: *const c_char) -> i32;
    "epoxy_glLinkProgram" link_program(program: u32);
    "epoxy_glPixelStorei" pixel_store_i(what: u32, value: i32);
    "epoxy_glReadPixels" read_pixels(x: i32, y: i32, width: i32, height: i32, format: u32, kind: u32, pixels: *mut c_void);
    "epoxy_glSamplerParameteri" sampler_parameter_i(sampler: u32, what: u32, value: i32);
    "epoxy_glShaderSource" shader_source(shader: u32, count: i32, text: *const *const c_char, lengths: *const i32);
    "epoxy_glTexBuffer" tex_buffer(target: u32, format: u32, buffer: u32);
    "epoxy_glTexParameteri" tex_parameter_i(target: u32, what: u32, value: i32);
    "epoxy_glTexStorage2D" tex_storage_2d(target: u32, levels: i32, format: u32, width: i32, height: i32);
    "epoxy_glTexSubImage2D" tex_sub_image_2d(target: u32, level: i32, x: i32, y: i32, width: i32, height: i32, format: u32, kind: u32, pixels: *const c_void);
    "epoxy_glUniform1i" uniform_1i(location: i32, value: i32);
    "epoxy_glUseProgram" use_program(program: u32);
    "epoxy_glViewport" viewport(x: i32, y: i32, width: i32, height: i32);
}

pub const ACTIVE_UNIFORMS: u32 = 0x8B86;
pub const BLEND: u32 = 0x0BE2;
pub const CLAMP_TO_BORDER: i32 = 0x812D;
pub const CLAMP_TO_EDGE: i32 = 0x812F;
pub const COLOR: u32 = 0x1800;
pub const COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub const COMPILE_STATUS: u32 = 0x8B81;
pub const CULL_FACE: u32 = 0x0B44;
pub const DEPTH_TEST: u32 = 0x0B71;
pub const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
pub const DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
pub const FRAGMENT_SHADER: u32 = 0x8B30;
pub const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
pub const FRAMEBUFFER_SRGB: u32 = 0x8DB9;
pub const LINEAR: i32 = 0x2601;
pub const LINEAR_MIPMAP_LINEAR: i32 = 0x2703;
pub const LINK_STATUS: u32 = 0x8B82;
pub const NEAREST: i32 = 0x2600;
pub const R16F: u32 = 0x822D;
pub const R8: u32 = 0x8229;
pub const R8UI: u32 = 0x8232;
pub const RED: u32 = 0x1903;
pub const RENDERER: u32 = 0x1F01;
pub const READ_FRAMEBUFFER: u32 = 0x8CA8;
pub const READ_FRAMEBUFFER_BINDING: u32 = 0x8CAA;
pub const RG16: u32 = 0x822C;
pub const RG16F: u32 = 0x822F;
pub const RGBA: u32 = 0x1908;
pub const RGBA16F: u32 = 0x881A;
pub const RGBA8: u32 = 0x8058;
pub const SCISSOR_TEST: u32 = 0x0C11;
pub const STREAM_DRAW: u32 = 0x88E0;
pub const TEXTURE0: u32 = 0x84C0;
pub const TEXTURE_2D: u32 = 0x0DE1;
pub const TEXTURE_BASE_LEVEL: u32 = 0x813C;
pub const TEXTURE_BUFFER: u32 = 0x8C2A;
pub const TEXTURE_MAG_FILTER: u32 = 0x2800;
pub const TEXTURE_MAX_LEVEL: u32 = 0x813D;
pub const TEXTURE_MIN_FILTER: u32 = 0x2801;
pub const TEXTURE_WRAP_S: u32 = 0x2802;
pub const TEXTURE_WRAP_T: u32 = 0x2803;
pub const TRIANGLES: u32 = 0x0004;
pub const UNIFORM_BUFFER: u32 = 0x8A11;
pub const UNPACK_ALIGNMENT: u32 = 0x0CF5;
pub const UNSIGNED_BYTE: u32 = 0x1401;
pub const VERSION: u32 = 0x1F02;
pub const VERTEX_SHADER: u32 = 0x8B31;
