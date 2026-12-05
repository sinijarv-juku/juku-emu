// The CRT display's shaders on the Mac (spec §7.2): the entry points of the
// passes in frontends/shared/CRTPasses.h, which Shaders.hlsl runs too, and
// the decode pass.

#include <metal_stdlib>

using namespace metal;

#include "../../shared/CRTShared.h"
#include "../../shared/CRTPasses.h"

struct VertexOut {
    float4 position [[ position ]];
};

// One triangle covering the whole target.
vertex VertexOut vsh_fullscreen(uint vid [[ vertex_id ]])
{
    float2 p = float2((vid << 1) & 2, vid & 2);
    VertexOut out;
    out.position = float4(p * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

// ---- Pass 1: decode ---------------------------------------------------------
// Renders the raster canvas (one texel per pixel clock × raster line): beam on
// (1) or off (0). Bit 7 of each byte is the leftmost pixel.
fragment float fsh_decode(VertexOut in [[ stage_in ]],
                          constant CRTUniforms &u [[ buffer(0) ]],
                          texture2d<uint, access::read> video [[ texture(0) ]])
{
    float2 c = floor(in.position.xy) - u.active.xy;

    if (any(c < 0.0) || any(c >= u.active.zw)) {
        return 0.0;
    }

    uint px = uint(c.x);
    uint byte = video.read(uint2(px >> 3, uint(c.y))).r;
    return float((byte >> (7 - (px & 7))) & 1);
}

// ---- The other passes (CRTPasses.h) ---------------------------------------------

fragment float2 fsh_persist(VertexOut in [[ stage_in ]],
                            constant CRTUniforms &u [[ buffer(0) ]],
                            texture2d<float> beam [[ texture(0) ]],
                            texture2d<float> prev [[ texture(1) ]])
{
    return persistPass(u, beam, prev, in.position.xy);
}

fragment float4 fsh_room(VertexOut in [[ stage_in ]],
                         constant CRTUniforms &u [[ buffer(0) ]])
{
    return roomPass(u, in.position.xy);
}

fragment Scene fsh_scene(VertexOut in [[ stage_in ]],
                         constant CRTUniforms &u [[ buffer(0) ]],
                         texture2d<float> room [[ texture(0) ]],
                         texture2d<float> badgeMask [[ texture(1) ]])
{
    return scenePass(u, room, badgeMask, in.position.xy);
}

fragment float4 fsh_crt(VertexOut in [[ stage_in ]],
                        constant CRTUniforms &u [[ buffer(0) ]],
                        texture2d<float> phosphor [[ texture(0) ]],
                        texture2d<float> still [[ texture(1) ]],
                        texture2d<float> walls [[ texture(2) ]])
{
    return crtPass(u, phosphor, still, walls, in.position.xy);
}

fragment float2 fsh_downsample(VertexOut in [[ stage_in ]],
                               texture2d<float> above [[ texture(0) ]])
{
    return downsamplePass(above, in.position.xy);
}

fragment float4 fsh_flat(VertexOut in [[ stage_in ]],
                         constant CRTUniforms &u [[ buffer(0) ]],
                         texture2d<float> beam [[ texture(0) ]])
{
    return flatPass(u, beam, in.position.xy);
}
