//! Direct3D 12 renderer (spec §7, §11.5): the passes of
//! frontends/macos/src/Renderer.m, with the shaders in Shaders.hlsl.
//!
//! Each draw runs decode (the frame's bytes → the beam canvas), persistence
//! (the beam → the phosphor, ping-pong) and the output pass into the swap
//! chain: the CRT picture of the phosphor, or the flat pass of the beam with
//! CRT Effects off. The CRT picture is drawn over the scene round it, the
//! room, the monitor and the glass (ps_scene), which is drawn into two
//! textures of the swap chain's size only when it changes; the room behind
//! the monitor (ps_room) is drawn into a texture of its own when the Room
//! setting changes. Up to three draws are in flight, each with a command
//! allocator and a buffer of video bytes of its own, as the Mac's semaphore
//! and textures do.
//!
//! A snapshot's thumbnail is drawn by the same passes into textures of its
//! own, off the screen (`thumbnail`), so the window's phosphor is left alone.

use std::mem::ManuallyDrop;

use juku::Frame;
use juku::video::RASTER_SIZE;
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObjectEx};
use windows::core::{Interface, Result};


// The CRT display's constants, uniforms and settings (spec §7.3), which the
// Mac's renderer shares: the raster's canvas, the glass, the Zoom setting,
// the uniforms of a draw and the tube's place in the drawable.
pub use juku::crt::*;

const IN_FLIGHT: usize = 3;
const BUFFERS: u32 = 3;
const BACKBUFFER_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const SWAP_CHAIN_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

static VS_FULLSCREEN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs_fullscreen.cso"));
static PS_DECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_decode.cso"));
static PS_PERSIST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_persist.cso"));
static PS_DOWNSAMPLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_downsample.cso"));
static PS_ROOM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_room.cso"));
static PS_SCENE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_scene.cso"));
static PS_CRT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_crt.cso"));
static PS_FLAT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_flat.cso"));

// CrtUniforms, CRTShared.h's, is passed as root constants.
const UNIFORM_WORDS: u32 = (size_of::<CrtUniforms>() / 4) as u32;

/// The number of mip levels of a full chain for the canvas: 9.
const MIPS: usize = (32 - (CANVAS_WIDTH | CANVAS_HEIGHT).leading_zeros()) as usize;

// Descriptor tables of four views (t0, t1, t2, t3), one per way a pass is fed.
const VIEWS: usize = 4;
const TABLE_DECODE: usize = 0; // + in-flight slot: [null, null, null, video]
const TABLE_PERSIST: usize = TABLE_DECODE + IN_FLIGHT; // + previous phosphor: [beam, phosphor, null, null]
const TABLE_FLAT: usize = TABLE_PERSIST + 2; // [beam, null, null, null]
const TABLE_CRT: usize = TABLE_FLAT + 1; // + phosphor: [phosphor, scene, scene wall, null]
const TABLE_MIP: usize = TABLE_CRT + 2; // + phosphor × (MIPS − 1) + level − 1: [the level above, null, null, null]
const TABLE_ROOM: usize = TABLE_MIP + 2 * (MIPS - 1); // [null, null, null, null]
const TABLE_SCENE: usize = TABLE_ROOM + 1; // [room, badge, null, null]
const TABLES: usize = TABLE_SCENE + 1;

// The thumbnail's tables, after the window's.
const TABLE_THUMB_DECODE: usize = TABLES; // [null, null, null, video]
const TABLE_THUMB_PERSIST: usize = TABLE_THUMB_DECODE + 1; // [beam, null, null, null]: no afterglow
const TABLE_THUMB_FLAT: usize = TABLE_THUMB_PERSIST + 1; // [beam, null, null, null]
const TABLE_THUMB_CRT: usize = TABLE_THUMB_FLAT + 1; // [phosphor, scene, scene wall, null]
const TABLE_THUMB_MIP: usize = TABLE_THUMB_CRT + 1; // + level − 1: [the level above, null, null, null]
const ALL_TABLES: usize = TABLE_THUMB_MIP + MIPS - 1;

// Render target views.
const RTV_BEAM: usize = 0;
const RTV_PHOSPHOR: usize = 1; // + phosphor × MIPS + level
const RTV_BACKBUFFER: usize = RTV_PHOSPHOR + 2 * MIPS; // + index
const RTV_ROOM: usize = RTV_BACKBUFFER + BUFFERS as usize;
const RTV_SCENE: usize = RTV_ROOM + 1; // the scene and its wall, side by side
const RTV_THUMB_BEAM: usize = RTV_SCENE + 2;
const RTV_THUMB_PHOSPHOR: usize = RTV_THUMB_BEAM + 1; // + level
const RTV_THUMB_TARGET: usize = RTV_THUMB_PHOSPHOR + MIPS;
const RTV_THUMB_SCENE: usize = RTV_THUMB_TARGET + 1; // the scene and its wall
const RTVS: usize = RTV_THUMB_SCENE + 2;

// The scene round the picture is drawn into two textures (Shaders.hlsl,
// ps_scene): its light, and the points of the opening's wall.
const SCENE_FORMATS: [DXGI_FORMAT; 2] = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16_UNORM];

/// A snapshot's thumbnail: big enough for Explorer's largest icons (§6.8).
pub const THUMBNAIL_WIDTH: u32 = 640;
pub const THUMBNAIL_HEIGHT: u32 = 480;

fn rtv_phosphor(index: usize, level: usize) -> usize {
    RTV_PHOSPHOR + index * MIPS + level
}

fn table_mip(index: usize, level: usize) -> usize {
    TABLE_MIP + index * (MIPS - 1) + level - 1
}

/// What one draw in flight owns until the GPU is done with it.
struct InFlight {
    allocator: ID3D12CommandAllocator,
    fence_value: u64,
    video: ID3D12Resource, // upload heap, mapped
    video_bytes: *mut u8,
}

/// The thumbnail's textures, made the first time one is drawn. They rest in
/// the render target state between thumbnails.
struct Thumbnail {
    beam: ID3D12Resource,
    phosphor: ID3D12Resource,
    target: ID3D12Resource,
    scene: [ID3D12Resource; 2], // its own scene, resting as shader resources
    readback: ID3D12Resource,
    #[allow(dead_code)] // owns the memory video_bytes points into
    video: ID3D12Resource, // upload heap, mapped
    video_bytes: *mut u8,
}

pub struct Renderer {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    list: ID3D12GraphicsCommandList,
    root_signature: ID3D12RootSignature,
    decode: ID3D12PipelineState,
    persist: ID3D12PipelineState,
    downsample: ID3D12PipelineState,
    room_pipeline: ID3D12PipelineState,
    scene_pipeline: ID3D12PipelineState,
    crt: ID3D12PipelineState,
    flat: ID3D12PipelineState,
    swap_chain: IDXGISwapChain3,
    waitable: HANDLE,
    backbuffers: Vec<ID3D12Resource>,
    rtv_heap: ID3D12DescriptorHeap,
    rtv_size: usize,
    srv_heap: ID3D12DescriptorHeap,
    srv_size: usize,
    beam: ID3D12Resource,
    phosphor: [ID3D12Resource; 2],
    badge: ID3D12Resource, // the monitor badge's bitmap, from the core
    // The room behind the monitor, resting as a shader resource, and the
    // Room setting it holds.
    room: ID3D12Resource,
    room_drawn: Option<u32>,
    // The scene round the picture, the drawable's size, resting as shader
    // resources, made when the CRT picture is first drawn at that size, and
    // what it holds.
    scene: Option<[ID3D12Resource; 2]>,
    scene_drawn: Option<CrtUniforms>,
    in_flight: Vec<InFlight>,
    draws: u64,
    fence: ID3D12Fence,
    fence_value: u64,
    fence_event: HANDLE,
    width: u32,
    height: u32,
    thumbnail: Option<Thumbnail>,
    /// Real Size: the drawable's pixels to a millimeter of the screen, for
    /// the monitor drawn as large as it is, whatever the Zoom setting; 0 for
    /// the Zoom setting's view.
    pub real_size: f32,
}

fn transition(resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    transition_subresource(resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, before, after)
}

/// A transition of one subresource (here a mip level).
fn transition_subresource(
    resource: &ID3D12Resource,
    subresource: u32,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // Borrowed for the call: no reference is taken or released.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: subresource,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() }
}

fn heap(kind: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }
}

fn create_root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: VIEWS as u32,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    };
    let parameters = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: UNIFORM_WORDS },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        },
    ];
    // s0: bilinear, level 0 only (Metal's linearClamp has no mip filter); s1:
    // trilinear. Both read black outside the texture (clamp_to_zero). s2:
    // trilinear, the edge's texels outside (clamp_to_edge), for the badge
    // and the room.
    let sampler = |register, filter, max_lod| D3D12_STATIC_SAMPLER_DESC {
        Filter: filter,
        AddressU: if register == 2 { D3D12_TEXTURE_ADDRESS_MODE_CLAMP } else { D3D12_TEXTURE_ADDRESS_MODE_BORDER },
        AddressV: if register == 2 { D3D12_TEXTURE_ADDRESS_MODE_CLAMP } else { D3D12_TEXTURE_ADDRESS_MODE_BORDER },
        AddressW: if register == 2 { D3D12_TEXTURE_ADDRESS_MODE_CLAMP } else { D3D12_TEXTURE_ADDRESS_MODE_BORDER },
        MipLODBias: 0.0,
        MaxAnisotropy: 0,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        BorderColor: D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
        MinLOD: 0.0,
        MaxLOD: max_lod,
        ShaderRegister: register,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
    };
    let samplers = [
        sampler(0, D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, 0.0),
        sampler(1, D3D12_FILTER_MIN_MAG_MIP_LINEAR, D3D12_FLOAT32_MAX),
        sampler(2, D3D12_FILTER_MIN_MAG_MIP_LINEAR, D3D12_FLOAT32_MAX),
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: parameters.len() as u32,
        pParameters: parameters.as_ptr(),
        NumStaticSamplers: samplers.len() as u32,
        pStaticSamplers: samplers.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };

    let mut blob = None;
    let mut errors = None;
    let serialized = unsafe { D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, Some(&mut errors)) };

    if let Err(e) = serialized {
        if let Some(errors) = errors {
            let text = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer() as *const u8, errors.GetBufferSize()) };
            log!("root signature: {}", String::from_utf8_lossy(text));
        }

        return Err(e);
    }

    let blob = blob.unwrap();
    let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()) };
    unsafe { device.CreateRootSignature(0, bytes) }
}

/// A pipeline that draws `ps` over the whole of a target of each of
/// `targets`' formats.
fn create_pipeline(device: &ID3D12Device, root: &ID3D12RootSignature, ps: &[u8], targets: &[DXGI_FORMAT]) -> Result<ID3D12PipelineState> {
    let mut blend = D3D12_BLEND_DESC::default();
    let mut formats = [DXGI_FORMAT_UNKNOWN; 8];

    for (i, &format) in targets.iter().enumerate() {
        blend.RenderTarget[i].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        formats[i] = format;
    }

    let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        VS: bytecode(VS_FULLSCREEN),
        PS: bytecode(ps),
        BlendState: blend,
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: targets.len() as u32,
        RTVFormats: formats,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    unsafe { device.CreateGraphicsPipelineState(&desc) }
}

fn create_canvas(device: &ID3D12Device, format: DXGI_FORMAT, mips: u16) -> Result<ID3D12Resource> {
    create_texture(device, format, CANVAS_WIDTH, CANVAS_HEIGHT, mips, D3D12_RESOURCE_STATE_RENDER_TARGET)
}

/// A texture to draw into, in the state `state`.
fn create_texture(
    device: &ID3D12Device,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
    mips: u16,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width as u64,
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: mips,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let clear = D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] } };
    let mut resource = None;
    unsafe {
        device.CreateCommittedResource(
            &heap(D3D12_HEAP_TYPE_DEFAULT),
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            Some(&clear),
            &mut resource,
        )?
    };
    Ok(resource.unwrap())
}

/// The scene's two textures for a drawable of `width` × `height`, resting
/// as shader resources.
fn create_scene(device: &ID3D12Device, width: u32, height: u32) -> Result<[ID3D12Resource; 2]> {
    let state = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    Ok([
        create_texture(device, SCENE_FORMATS[0], width, height, 1, state)?,
        create_texture(device, SCENE_FORMATS[1], width, height, 1, state)?,
    ])
}

/// The monitor badge's mip levels: from the core's bitmap down to 32 pixels
/// wide, as small as the badge is drawn.
const BADGE_MIPS: usize = 5;

/// The monitor badge's bitmap (`juku::badge`) as a texture with mipmaps, each
/// level a 2 × 2 average of the one above, and the upload buffer `list`
/// copies it from, which must live until the list has run. The texture ends
/// in the pixel shader resource state.
fn create_badge(device: &ID3D12Device, list: &ID3D12GraphicsCommandList) -> Result<(ID3D12Resource, ID3D12Resource)> {
    use juku::badge::{MASK_HEIGHT, MASK_WIDTH, mask};
    let mut levels = vec![(MASK_WIDTH, MASK_HEIGHT, mask())];

    while levels.len() < BADGE_MIPS {
        let (w, h, above) = levels.last().unwrap();
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let at = |x: usize, y: usize| u32::from(above[y.min(h - 1) * w + x.min(w - 1)]);
        let level = (0..nh * nw)
            .map(|i| {
                let (x, y) = (2 * (i % nw), 2 * (i / nw));
                ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8
            })
            .collect();
        levels.push((nw, nh, level));
    }

    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: MASK_WIDTH as u64,
        Height: MASK_HEIGHT as u32,
        DepthOrArraySize: 1,
        MipLevels: BADGE_MIPS as u16,
        Format: DXGI_FORMAT_R8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let mut texture: Option<ID3D12Resource> = None;
    unsafe {
        device.CreateCommittedResource(
            &heap(D3D12_HEAP_TYPE_DEFAULT),
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
            &mut texture,
        )?
    };
    let texture = texture.unwrap();

    // Each level's rows padded to the copy's row pitch, each level placed
    // at the alignment a copy needs.
    let pitch = |w: usize| w.next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT as usize);
    let mut offsets = Vec::new();
    let mut size = 0usize;

    for (w, h, _) in &levels {
        size = size.next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as usize);
        offsets.push(size);
        size += pitch(*w) * h;
    }

    let upload = create_upload_buffer(device, size as u64)?;
    let mut bytes = std::ptr::null_mut();
    unsafe { upload.Map(0, None, Some(&mut bytes))? };
    let bytes: *mut u8 = bytes.cast();

    for ((w, h, level), offset) in levels.iter().zip(&offsets) {
        for y in 0..*h {
            unsafe { std::ptr::copy_nonoverlapping(level[y * w..].as_ptr(), bytes.add(offset + y * pitch(*w)), *w) };
        }
    }

    unsafe { upload.Unmap(0, None) };

    for (i, ((w, h, _), offset)) in levels.iter().zip(&offsets).enumerate() {
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(&upload) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: *offset as u64,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R8_UNORM,
                        Width: *w as u32,
                        Height: *h as u32,
                        Depth: 1,
                        RowPitch: pitch(*w) as u32,
                    },
                },
            },
        };
        let destination = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(&texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: i as u32 },
        };
        unsafe { list.CopyTextureRegion(&destination, 0, 0, 0, &source, None) };
    }

    unsafe { list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]) };
    Ok((texture, upload))
}

fn create_upload_buffer(device: &ID3D12Device, size: u64) -> Result<ID3D12Resource> {
    create_buffer(device, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, size)
}

fn create_buffer(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES, size: u64) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut resource = None;
    unsafe {
        device.CreateCommittedResource(&heap(kind), D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource)?
    };
    Ok(resource.unwrap())
}

impl Renderer {
    /// A renderer drawing into `hwnd`'s client area of `width` × `height`
    /// pixels.
    pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Renderer> {
        if cfg!(debug_assertions) {
            // The debug layer, if the Graphics Tools are installed.
            let mut debug: Option<ID3D12Debug> = None;

            if unsafe { D3D12GetDebugInterface(&mut debug) }.is_ok()
                && let Some(debug) = debug
            {
                unsafe { debug.EnableDebugLayer() };
                log!("Direct3D debug layer on");
            }
        }

        let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))? };
        let mut device: Option<ID3D12Device> = None;
        unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device)? };
        let device = device.unwrap();

        let queue: ID3D12CommandQueue = unsafe {
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?
        };

        let swap_chain_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            Format: BACKBUFFER_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: SWAP_CHAIN_FLAGS.0 as u32,
            ..Default::default()
        };
        let swap_chain: IDXGISwapChain3 = unsafe { factory.CreateSwapChainForHwnd(&queue, hwnd, &swap_chain_desc, None, None)? }.cast()?;
        // Alt+Enter is the app's own full screen (§11.3).
        unsafe { factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)? };
        unsafe { swap_chain.SetMaximumFrameLatency(1)? };
        let waitable = unsafe { swap_chain.GetFrameLatencyWaitableObject() };

        let rtv_heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: RTVS as u32,
                ..Default::default()
            })?
        };
        let srv_heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: (ALL_TABLES * VIEWS) as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?
        };
        let rtv_size = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) } as usize;
        let srv_size = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) } as usize;

        let root_signature = create_root_signature(&device)?;
        let decode = create_pipeline(&device, &root_signature, PS_DECODE, &[DXGI_FORMAT_R16_FLOAT])?;
        let persist = create_pipeline(&device, &root_signature, PS_PERSIST, &[DXGI_FORMAT_R16G16_FLOAT])?;
        let downsample = create_pipeline(&device, &root_signature, PS_DOWNSAMPLE, &[DXGI_FORMAT_R16G16_FLOAT])?;
        let room_pipeline = create_pipeline(&device, &root_signature, PS_ROOM, &[DXGI_FORMAT_R16G16B16A16_FLOAT])?;
        let scene_pipeline = create_pipeline(&device, &root_signature, PS_SCENE, &SCENE_FORMATS)?;
        let crt = create_pipeline(&device, &root_signature, PS_CRT, &[DXGI_FORMAT_B8G8R8A8_UNORM_SRGB])?;
        let flat = create_pipeline(&device, &root_signature, PS_FLAT, &[DXGI_FORMAT_B8G8R8A8_UNORM_SRGB])?;

        // The phosphor textures have mipmaps: the 3D bezel's wall is lit by
        // wide averages of the face (Shaders.hlsl, faceLight).
        let beam = create_canvas(&device, DXGI_FORMAT_R16_FLOAT, 1)?;
        let phosphor = [
            create_canvas(&device, DXGI_FORMAT_R16G16_FLOAT, MIPS as u16)?,
            create_canvas(&device, DXGI_FORMAT_R16G16_FLOAT, MIPS as u16)?,
        ];
        let room = create_texture(
            &device,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            ROOM_TEXTURE_WIDTH,
            ROOM_TEXTURE_HEIGHT,
            1,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
        )?;

        let mut in_flight = Vec::new();

        for _ in 0..IN_FLIGHT {
            let allocator: ID3D12CommandAllocator = unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)? };
            let video = create_upload_buffer(&device, RASTER_SIZE as u64)?;
            let mut bytes = std::ptr::null_mut();
            unsafe { video.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut bytes))? };
            in_flight.push(InFlight { allocator, fence_value: 0, video, video_bytes: bytes.cast() });
        }

        let list: ID3D12GraphicsCommandList =
            unsafe { device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &in_flight[0].allocator, None)? };
        let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? };
        let fence_event = unsafe { CreateEventW(None, false, false, None)? };
        // Copied in by the set-up commands below; the upload buffer lives
        // until they have run.
        let (badge, _badge_upload) = create_badge(&device, &list)?;

        let mut renderer = Renderer {
            device,
            queue,
            list,
            root_signature,
            decode,
            persist,
            downsample,
            room_pipeline,
            scene_pipeline,
            crt,
            flat,
            swap_chain,
            waitable,
            backbuffers: Vec::new(),
            rtv_heap,
            rtv_size,
            srv_heap,
            srv_size,
            beam,
            phosphor,
            badge,
            room,
            room_drawn: None,
            scene: None,
            scene_drawn: None,
            in_flight,
            draws: 0,
            fence,
            fence_value: 0,
            fence_event,
            width: width.max(1),
            height: height.max(1),
            thumbnail: None,
            real_size: 0.0,
        };

        renderer.create_views();
        renderer.create_backbuffer_views()?;

        // Start the phosphor dark; the canvases go to their resting state.
        unsafe {
            let list = &renderer.list;
            let black = [0.0f32; 4];
            for index in 0..2 {
                for level in 0..MIPS {
                    list.ClearRenderTargetView(renderer.rtv(rtv_phosphor(index, level)), &black, None);
                }
            }

            list.ResourceBarrier(&[
                transition(&renderer.beam, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE),
                transition(&renderer.phosphor[0], D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE),
                transition(&renderer.phosphor[1], D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE),
            ]);
            list.Close()?;
            renderer.queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        }

        renderer.wait_idle();
        renderer.log_debug_messages();
        Ok(renderer)
    }

    fn rtv(&self, index: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let start = unsafe { self.rtv_heap.GetCPUDescriptorHandleForHeapStart() };
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + index * self.rtv_size }
    }

    fn srv_cpu(&self, index: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let start = unsafe { self.srv_heap.GetCPUDescriptorHandleForHeapStart() };
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + index * self.srv_size }
    }

    fn table(&self, table: usize) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        let start = unsafe { self.srv_heap.GetGPUDescriptorHandleForHeapStart() };
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + (table * VIEWS * self.srv_size) as u64 }
    }

    /// Views [t0, t1, t2, t3] of table `t`.
    fn fill(&self, t: usize, views: [(Option<&ID3D12Resource>, &D3D12_SHADER_RESOURCE_VIEW_DESC); VIEWS]) {
        for (i, (resource, desc)) in views.into_iter().enumerate() {
            unsafe { self.device.CreateShaderResourceView(resource, Some(desc), self.srv_cpu(t * VIEWS + i)) };
        }
    }

    /// The canvases' and the room's render target views and every
    /// descriptor table but those of the scene, which has its own
    /// (create_scene_views).
    fn create_views(&self) {
        let null_texture = shader_view(DXGI_FORMAT_R16_FLOAT, 0, 1);
        let null_buffer = video_view();
        let beam = shader_view(DXGI_FORMAT_R16_FLOAT, 0, 1);
        let phosphor = shader_view(DXGI_FORMAT_R16G16_FLOAT, 0, u32::MAX);
        let badge = shader_view(DXGI_FORMAT_R8_UNORM, 0, u32::MAX);
        let room = shader_view(DXGI_FORMAT_R16G16B16A16_FLOAT, 0, 1);
        let null = (None, &null_texture);

        for (slot, frame) in self.in_flight.iter().enumerate() {
            self.fill(TABLE_DECODE + slot, [null, null, null, (Some(&frame.video), &null_buffer)]);
        }

        for (i, previous) in self.phosphor.iter().enumerate() {
            self.fill(TABLE_PERSIST + i, [(Some(&self.beam), &beam), (Some(previous), &phosphor), null, (None, &null_buffer)]);
        }

        self.fill(TABLE_FLAT, [(Some(&self.beam), &beam), null, null, (None, &null_buffer)]);
        self.fill(TABLE_ROOM, [null, null, null, (None, &null_buffer)]);
        self.fill(TABLE_SCENE, [(Some(&self.room), &room), (Some(&self.badge), &badge), null, (None, &null_buffer)]);

        // Each mip level is drawn from the one above it.
        for (index, phosphor) in self.phosphor.iter().enumerate() {
            for level in 1..MIPS {
                let above = shader_view(DXGI_FORMAT_R16G16_FLOAT, level as u32 - 1, 1);
                self.fill(table_mip(index, level), [(Some(phosphor), &above), null, null, (None, &null_buffer)]);
            }
        }

        unsafe {
            self.device.CreateRenderTargetView(&self.beam, None, self.rtv(RTV_BEAM));
            self.device.CreateRenderTargetView(&self.room, None, self.rtv(RTV_ROOM));

            for (index, phosphor) in self.phosphor.iter().enumerate() {
                for level in 0..MIPS {
                    self.device.CreateRenderTargetView(phosphor, Some(&phosphor_target(level)), self.rtv(rtv_phosphor(index, level)));
                }
            }
        }
    }

    /// The views of the scene's textures `scene`: their render targets from
    /// `rtv` on, and the CRT pass's tables from `table` on, one for each
    /// phosphor in `phosphor`.
    fn create_scene_views(&self, scene: &[ID3D12Resource; 2], rtv: usize, table: usize, phosphor: &[&ID3D12Resource]) {
        let null_buffer = video_view();
        let views = SCENE_FORMATS.map(|format| shader_view(format, 0, 1));

        for (i, phosphor) in phosphor.iter().enumerate() {
            let phosphor_view = shader_view(DXGI_FORMAT_R16G16_FLOAT, 0, u32::MAX);
            self.fill(
                table + i,
                [(Some(phosphor), &phosphor_view), (Some(&scene[0]), &views[0]), (Some(&scene[1]), &views[1]), (None, &null_buffer)],
            );
        }

        for (i, texture) in scene.iter().enumerate() {
            unsafe { self.device.CreateRenderTargetView(texture, None, self.rtv(rtv + i)) };
        }
    }

    /// The thumbnail's textures and their views.
    fn create_thumbnail(&self) -> Result<Thumbnail> {
        let device = &self.device;
        let beam = create_canvas(device, DXGI_FORMAT_R16_FLOAT, 1)?;
        let phosphor = create_canvas(device, DXGI_FORMAT_R16G16_FLOAT, MIPS as u16)?;
        let target = create_texture(
            device,
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            THUMBNAIL_WIDTH,
            THUMBNAIL_HEIGHT,
            1,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        )?;
        let scene = create_scene(device, THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT)?;
        let size = (THUMBNAIL_WIDTH * 4 * THUMBNAIL_HEIGHT) as u64;
        let readback = create_buffer(device, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, size)?;
        let video = create_upload_buffer(device, RASTER_SIZE as u64)?;
        let mut bytes = std::ptr::null_mut();
        unsafe { video.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut bytes))? };

        let null_texture = shader_view(DXGI_FORMAT_R16_FLOAT, 0, 1);
        let null = (None, &null_texture);
        let null_buffer = video_view();
        let beam_view = shader_view(DXGI_FORMAT_R16_FLOAT, 0, 1);

        self.fill(TABLE_THUMB_DECODE, [null, null, null, (Some(&video), &null_buffer)]);
        // With no picture before it, the phosphor holds only the beam.
        let no_phosphor = shader_view(DXGI_FORMAT_R16G16_FLOAT, 0, 1);
        self.fill(TABLE_THUMB_PERSIST, [(Some(&beam), &beam_view), (None, &no_phosphor), null, (None, &null_buffer)]);
        self.fill(TABLE_THUMB_FLAT, [(Some(&beam), &beam_view), null, null, (None, &null_buffer)]);
        self.create_scene_views(&scene, RTV_THUMB_SCENE, TABLE_THUMB_CRT, &[&phosphor]);

        for level in 1..MIPS {
            let above = shader_view(DXGI_FORMAT_R16G16_FLOAT, level as u32 - 1, 1);
            self.fill(TABLE_THUMB_MIP + level - 1, [(Some(&phosphor), &above), null, null, (None, &null_buffer)]);
        }

        unsafe {
            device.CreateRenderTargetView(&beam, None, self.rtv(RTV_THUMB_BEAM));

            for level in 0..MIPS {
                device.CreateRenderTargetView(&phosphor, Some(&phosphor_target(level)), self.rtv(RTV_THUMB_PHOSPHOR + level));
            }

            device.CreateRenderTargetView(&target, None, self.rtv(RTV_THUMB_TARGET));
        }

        Ok(Thumbnail { beam, phosphor, target, scene, readback, video, video_bytes: bytes.cast() })
    }

    /// The screen as the window shows it, at THUMBNAIL_WIDTH ×
    /// THUMBNAIL_HEIGHT with no afterglow, as BGRA rows of sRGB pixels
    /// (Renderer.m, pngForFrame). None if it could not be drawn.
    pub fn thumbnail(&mut self, frame: &Frame, settings: &CrtSettings) -> Option<Vec<u8>> {
        let pixels = self.draw_thumbnail(frame, settings);
        self.log_debug_messages();

        match pixels {
            Ok(pixels) => Some(pixels),
            Err(e) => {
                log!("drawing the thumbnail: {e}");
                None
            }
        }
    }

    /// Draws the room into its texture, before what the list draws next, if
    /// the Room setting `environment` is not what it holds. The list's root
    /// constants must be for that setting.
    fn encode_room(&mut self, environment: u32) {
        if self.room_drawn == Some(environment) {
            return;
        }

        unsafe {
            self.list.ResourceBarrier(&[transition(
                &self.room,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )]);
            self.pass(RTV_ROOM, ROOM_TEXTURE_WIDTH, ROOM_TEXTURE_HEIGHT, &self.room_pipeline, TABLE_ROOM);
            self.list.ResourceBarrier(&[transition(
                &self.room,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            )]);
        }

        self.room_drawn = Some(environment);
    }

    /// Draws the scene into `scene`, whose render targets start at `rtv`,
    /// of `width` × `height`, with the room drawn first if it must be. The
    /// textures rest as shader resources before and after.
    fn encode_scene(&mut self, scene: &[ID3D12Resource; 2], rtv: usize, width: u32, height: u32, environment: u32) {
        self.encode_room(environment);
        let to = |r, before, after| transition(r, before, after);
        let (shader, target) = (D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);

        unsafe {
            self.list.ResourceBarrier(&[to(&scene[0], shader, target), to(&scene[1], shader, target)]);
            self.pass_into(rtv, 2, width, height, &self.scene_pipeline, TABLE_SCENE);
            self.list.ResourceBarrier(&[to(&scene[0], target, shader), to(&scene[1], target, shader)]);
        }
    }

    /// The phosphor's mip levels below the first, each drawn from the one
    /// above it, for the light on the bezel's wall and the halation; `rtv`
    /// is the first level's render target and `table` gives the table that
    /// draws a level. The phosphor ends as a shader resource.
    fn encode_mipmaps(&self, phosphor: &ID3D12Resource, rtv: usize, table: impl Fn(usize) -> usize) {
        for level in 1..MIPS {
            unsafe {
                self.list.ResourceBarrier(&[transition_subresource(
                    phosphor,
                    (level - 1) as u32,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                )]);
            }

            let (w, h) = ((CANVAS_WIDTH >> level).max(1), (CANVAS_HEIGHT >> level).max(1));
            self.pass(rtv + level, w, h, &self.downsample, table(level));
        }

        unsafe {
            self.list.ResourceBarrier(&[transition_subresource(
                phosphor,
                (MIPS - 1) as u32,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            )]);
        }
    }

    fn draw_thumbnail(&mut self, frame: &Frame, settings: &CrtSettings) -> Result<Vec<u8>> {
        if self.thumbnail.is_none() {
            self.thumbnail = Some(self.create_thumbnail()?);
        }

        // Every draw in flight is done, so any allocator can be used.
        self.wait_idle();
        let t = self.thumbnail.take().unwrap();
        unsafe { std::ptr::copy_nonoverlapping(frame.data.as_ptr(), t.video_bytes, RASTER_SIZE) };
        let drawn = self.record_thumbnail(&t, settings);
        self.thumbnail = Some(t);
        drawn?;

        self.wait_idle();
        let t = self.thumbnail.as_ref().unwrap();
        let size = (THUMBNAIL_WIDTH * 4 * THUMBNAIL_HEIGHT) as usize;
        let mut mapped = std::ptr::null_mut();

        unsafe {
            t.readback.Map(0, Some(&D3D12_RANGE { Begin: 0, End: size }), Some(&mut mapped))?;
            let pixels = std::slice::from_raw_parts(mapped as *const u8, size).to_vec();
            t.readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            Ok(pixels)
        }
    }

    /// The thumbnail's passes, into its own textures, and the copy of the
    /// picture into its readback buffer.
    fn record_thumbnail(&mut self, t: &Thumbnail, settings: &CrtSettings) -> Result<()> {
        // A long time since the last picture: no afterglow from an old one.
        let (width, height) = (THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
        let uniforms = self.uniforms(width, height, 10.0, settings, true);
        let allocator = self.in_flight[0].allocator.clone();
        let row_pitch = width * 4;

        unsafe {
            allocator.Reset()?;
            self.list.Reset(&allocator, None)?;
            self.list.SetGraphicsRootSignature(&self.root_signature);
            self.list.SetDescriptorHeaps(&[Some(self.srv_heap.clone())]);
            self.list.SetGraphicsRoot32BitConstants(0, UNIFORM_WORDS, (&raw const uniforms).cast(), 0);
            self.list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }

        self.pass(RTV_THUMB_BEAM, CANVAS_WIDTH, CANVAS_HEIGHT, &self.decode, TABLE_THUMB_DECODE);
        unsafe { self.list.ResourceBarrier(&[transition(&t.beam, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]) };
        self.pass(RTV_THUMB_PHOSPHOR, CANVAS_WIDTH, CANVAS_HEIGHT, &self.persist, TABLE_THUMB_PERSIST);

        // The thumbnail's scene is its own too: the window's is of another
        // size.
        if settings.crt_effects {
            self.encode_mipmaps(&t.phosphor, RTV_THUMB_PHOSPHOR, |level| TABLE_THUMB_MIP + level - 1);
            self.encode_scene(&t.scene, RTV_THUMB_SCENE, width, height, uniforms.environment);
            self.pass(RTV_THUMB_TARGET, width, height, &self.crt, TABLE_THUMB_CRT);
        } else {
            unsafe {
                self.list.ResourceBarrier(&[transition(&t.phosphor, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
            }
            self.pass(RTV_THUMB_TARGET, width, height, &self.flat, TABLE_THUMB_FLAT);
        }

        unsafe {
            let list = &self.list;
            list.ResourceBarrier(&[transition(&t.target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let destination = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&t.readback),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
                            Width: width,
                            Height: height,
                            Depth: 1,
                            RowPitch: row_pitch,
                        },
                    },
                },
            };
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&t.target),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&destination, 0, 0, 0, &source, None);

            // Back to rest.
            list.ResourceBarrier(&[
                transition(&t.target, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
                transition(&t.beam, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
                transition(&t.phosphor, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
            ]);
            list.Close()?;
            self.queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        }

        Ok(())
    }

    fn create_backbuffer_views(&mut self) -> Result<()> {
        let desc = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        self.backbuffers.clear();

        for i in 0..BUFFERS {
            let buffer: ID3D12Resource = unsafe { self.swap_chain.GetBuffer(i)? };
            unsafe { self.device.CreateRenderTargetView(&buffer, Some(&desc), self.rtv(RTV_BACKBUFFER + i as usize)) };
            self.backbuffers.push(buffer);
        }

        Ok(())
    }

    /// Waits until the GPU has finished all work given to it.
    fn wait_idle(&mut self) {
        self.fence_value += 1;

        unsafe {
            if self.queue.Signal(&self.fence, self.fence_value).is_ok()
                && self.fence.GetCompletedValue() < self.fence_value
                && self.fence.SetEventOnCompletion(self.fence_value, self.fence_event).is_ok()
            {
                WaitForSingleObjectEx(self.fence_event, INFINITE, false);
            }
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Debug builds: logs what the Direct3D debug layer has to say, if it is
    /// installed (Windows' optional Graphics Tools).
    fn log_debug_messages(&self) {
        if !cfg!(debug_assertions) {
            return;
        }

        let Ok(queue) = self.device.cast::<ID3D12InfoQueue>() else {
            return;
        };

        unsafe {
            for i in 0..queue.GetNumStoredMessages() {
                let mut len = 0;
                let _ = queue.GetMessage(i, None, &mut len);
                let mut buffer = vec![0u64; len.div_ceil(8)];
                let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();

                if queue.GetMessage(i, Some(message), &mut len).is_ok() {
                    let text = std::slice::from_raw_parts((*message).pDescription, (*message).DescriptionByteLength);
                    log!("Direct3D: {}", String::from_utf8_lossy(text).trim_end_matches('\0'));
                }
            }

            queue.ClearStoredMessages();
        }
    }

    /// Resizes the swap chain to a client area of `width` × `height` pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));

        if (width, height) == (self.width, self.height) {
            return;
        }

        self.wait_idle();
        self.backbuffers.clear();
        // The scene is made again at the new size when it is next drawn.
        self.scene = None;
        self.scene_drawn = None;
        let resized = unsafe { self.swap_chain.ResizeBuffers(BUFFERS, width, height, DXGI_FORMAT_UNKNOWN, SWAP_CHAIN_FLAGS) };

        if let Err(e) = resized.and_then(|()| self.create_backbuffer_views()) {
            log!("resizing the swap chain: {e}");
            return;
        }

        self.width = width;
        self.height = height;
    }

    /// The uniforms for a drawable of `width` × `height` (crt::uniforms).
    /// `thumbnail`: the view of a snapshot's thumbnail, never Real Size.
    fn uniforms(&self, width: u32, height: u32, elapsed: f64, settings: &CrtSettings, thumbnail: bool) -> CrtUniforms {
        juku::crt::uniforms(settings, width as f32, height as f32, elapsed, self.real_size, thumbnail)
    }

    /// One full-screen pass into `rtv` of `width` × `height`, fed by `table`.
    fn pass(&self, rtv: usize, width: u32, height: u32, pipeline: &ID3D12PipelineState, table: usize) {
        self.pass_into(rtv, 1, width, height, pipeline, table);
    }

    /// One full-screen pass into the `targets` render targets from `rtv` on,
    /// each of `width` × `height`, fed by `table`.
    fn pass_into(&self, rtv: usize, targets: u32, width: u32, height: u32, pipeline: &ID3D12PipelineState, table: usize) {
        let viewport = D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: width as f32, Height: height as f32, MinDepth: 0.0, MaxDepth: 1.0 };
        let scissor = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };

        unsafe {
            self.list.SetPipelineState(pipeline);
            self.list.SetGraphicsRootDescriptorTable(1, self.table(table));
            self.list.RSSetViewports(&[viewport]);
            self.list.RSSetScissorRects(&[scissor]);
            // The targets' views are side by side in the heap.
            self.list.OMSetRenderTargets(targets, Some(&self.rtv(rtv)), true, None);
            self.list.DrawInstanced(3, 1, 0, 0);
        }
    }

    /// Draws `frame`. `elapsed` is the time in seconds the phosphor has had
    /// to decay since the picture held by the previous draw. Returns false,
    /// drawing nothing, if the swap chain cannot take a picture yet.
    pub fn draw(&mut self, frame: &Frame, elapsed: f64, settings: &CrtSettings) -> bool {
        // Never block the emulation: a draw that cannot be shown yet waits
        // for the next tick.
        if unsafe { WaitForSingleObjectEx(self.waitable, 0, false) } != windows::Win32::Foundation::WAIT_OBJECT_0 {
            return false;
        }

        let drawn = self.record(frame, elapsed, settings);
        self.log_debug_messages();

        match drawn {
            Ok(()) => true,
            Err(e) => {
                log!("drawing: {e}");
                false
            }
        }
    }

    /// The scene's textures for the swap chain's size, made with their views
    /// if they are not there. Making them rewrites the CRT pass's tables, so
    /// it waits for the draws in flight first.
    fn window_scene(&mut self) -> Result<[ID3D12Resource; 2]> {
        if let Some(scene) = &self.scene {
            return Ok(scene.clone());
        }

        self.wait_idle();
        let scene = create_scene(&self.device, self.width, self.height)?;
        let phosphor = [&self.phosphor[0], &self.phosphor[1]];
        self.create_scene_views(&scene, RTV_SCENE, TABLE_CRT, &phosphor);
        self.scene = Some(scene.clone());
        self.scene_drawn = None;
        Ok(scene)
    }

    fn record(&mut self, frame: &Frame, elapsed: f64, settings: &CrtSettings) -> Result<()> {
        // The scene is made before the list is recorded: making it waits for
        // the draws in flight.
        let scene = if settings.crt_effects { Some(self.window_scene()?) } else { None };
        let slot = (self.draws % IN_FLIGHT as u64) as usize;
        let previous = (self.draws & 1) as usize;
        let current = previous ^ 1;

        // The slot's last draw must be done with its allocator and bytes.
        let done = self.in_flight[slot].fence_value;

        unsafe {
            if self.fence.GetCompletedValue() < done {
                self.fence.SetEventOnCompletion(done, self.fence_event)?;
                WaitForSingleObjectEx(self.fence_event, INFINITE, false);
            }
        }

        unsafe { std::ptr::copy_nonoverlapping(frame.data.as_ptr(), self.in_flight[slot].video_bytes, RASTER_SIZE) };

        let uniforms = self.uniforms(self.width, self.height, elapsed, settings, false);
        let backbuffer_index = unsafe { self.swap_chain.GetCurrentBackBufferIndex() } as usize;
        let backbuffer = self.backbuffers[backbuffer_index].clone();
        let allocator = self.in_flight[slot].allocator.clone();
        let to_target = |r| transition(r, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
        let to_shader = |r| transition(r, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);

        unsafe {
            allocator.Reset()?;
            self.list.Reset(&allocator, None)?;
            self.list.SetGraphicsRootSignature(&self.root_signature);
            self.list.SetDescriptorHeaps(&[Some(self.srv_heap.clone())]);
            self.list.SetGraphicsRoot32BitConstants(0, UNIFORM_WORDS, (&raw const uniforms).cast(), 0);
            self.list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            self.list.ResourceBarrier(&[to_target(&self.beam)]);
        }

        self.pass(RTV_BEAM, CANVAS_WIDTH, CANVAS_HEIGHT, &self.decode, TABLE_DECODE + slot);
        unsafe { self.list.ResourceBarrier(&[to_shader(&self.beam), to_target(&self.phosphor[current])]) };
        self.pass(rtv_phosphor(current, 0), CANVAS_WIDTH, CANVAS_HEIGHT, &self.persist, TABLE_PERSIST + previous);

        if let Some(scene) = &scene {
            self.encode_mipmaps(&self.phosphor[current], rtv_phosphor(current, 0), |level| table_mip(current, level));

            // The scene, if it is not what its textures hold. Draws still in
            // flight read them before this one writes them: the queue runs
            // them in order.
            if self.scene_drawn.is_none_or(|drawn| scene_changed(&uniforms, &drawn)) {
                self.encode_scene(scene, RTV_SCENE, self.width, self.height, uniforms.environment);
                self.scene_drawn = Some(uniforms);
            }
        } else {
            unsafe { self.list.ResourceBarrier(&[to_shader(&self.phosphor[current])]) };
        }

        unsafe {
            self.list.ResourceBarrier(&[transition(&backbuffer, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
        }

        if scene.is_some() {
            self.pass(RTV_BACKBUFFER + backbuffer_index, self.width, self.height, &self.crt, TABLE_CRT + current);
        } else {
            self.pass(RTV_BACKBUFFER + backbuffer_index, self.width, self.height, &self.flat, TABLE_FLAT);
        }

        unsafe {
            self.list.ResourceBarrier(&[transition(&backbuffer, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PRESENT)]);
            self.list.Close()?;
            self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;

            self.fence_value += 1;
            self.queue.Signal(&self.fence, self.fence_value)?;
        }

        self.in_flight[slot].fence_value = self.fence_value;
        self.draws += 1;
        Ok(())
    }
}

fn shader_view(format: DXGI_FORMAT, first: u32, mips: u32) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: first, MipLevels: mips, ..Default::default() },
        },
    }
}

/// The view of a video buffer, the core's raster as bytes; with no buffer,
/// the null view a table's t3 takes in the passes that do not read it.
fn video_view() -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8_UINT,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: RASTER_SIZE as u32, ..Default::default() },
        },
    }
}

/// The render target view of a phosphor's mip level.
fn phosphor_target(level: usize) -> D3D12_RENDER_TARGET_VIEW_DESC {
    D3D12_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT_R16G16_FLOAT,
        ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_RTV { MipSlice: level as u32, PlaneSlice: 0 } },
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.wait_idle();
    }
}
