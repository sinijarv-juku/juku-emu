// The CRT display's shaders on Windows (spec §7.2, §11.5): the entry points
// of the passes in frontends/shared/CRTPasses.h, which Shaders.metal runs
// too, and the decode pass. build.rs compiles each entry point to shader
// model 5.1, with warnings as errors.

#include "../../shared/CRTShared.h"
#include "../../shared/CRTPasses.h"

cbuffer Uniforms : register(b0) { CRTUniforms u; };

// Every pass gets the same table of four views and uses the ones it needs;
// the others are null.
Texture2D<float4> tex0 : register(t0);
Texture2D<float4> tex1 : register(t1);
Texture2D<float4> tex2 : register(t2);
Buffer<uint> video : register(t3);  // the core's raster, 64 bytes × 313 lines

// One triangle covering the whole target.
float4 vs_fullscreen(uint vid : SV_VertexID) : SV_Position
{
    float2 p = float2((vid << 1) & 2, vid & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

// ---- Pass 1: decode ---------------------------------------------------------
// Renders the raster canvas (one texel per pixel clock × raster line): beam on
// (1) or off (0). Bit 7 of each byte is the leftmost pixel. Unlike the Metal
// version, which reads a texture, the bytes come straight from a buffer, at
// active.z / 8 bytes per line.
float ps_decode(float4 position : SV_Position) : SV_Target
{
    float2 c = floor(position.xy) - u.active.xy;

    if (any(c < 0.0) || any(c >= u.active.zw)) {
        return 0.0;
    }

    uint px = uint(c.x);
    uint bytesPerLine = uint(u.active.z) >> 3;
    uint b = video[uint(c.y) * bytesPerLine + (px >> 3)];
    return float((b >> (7 - (px & 7))) & 1);
}

// ---- The other passes (CRTPasses.h) ---------------------------------------------

// tex0 is the beam, tex1 the previous phosphor.
float2 ps_persist(float4 position : SV_Position) : SV_Target
{
    return persistPass(u, tex0, tex1, position.xy);
}

float4 ps_room(float4 position : SV_Position) : SV_Target
{
    return roomPass(u, position.xy);
}

// tex0 is the room, tex1 the badge's bitmap.
Scene ps_scene(float4 position : SV_Position)
{
    return scenePass(u, tex0, tex1, position.xy);
}

// tex0 is the phosphor, tex1 and tex2 the scene's two textures.
float4 ps_crt(float4 position : SV_Position) : SV_Target
{
    return crtPass(u, tex0, tex1, tex2, position.xy);
}

// tex0 is the level above.
float2 ps_downsample(float4 position : SV_Position) : SV_Target
{
    return downsamplePass(tex0, position.xy);
}

// tex0 is the beam canvas.
float4 ps_flat(float4 position : SV_Position) : SV_Target
{
    return flatPass(u, tex0, position.xy);
}
