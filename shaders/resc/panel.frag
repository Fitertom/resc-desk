#version 450
// The frame onto a monitor that is turned or HDR, on the GPU (drm.rs direct frames): each
// panel pixel takes the frame's pixel shown there (monitors.rs `from_panel`), as PQ BT.2020
// 10-bit when `hdr`, exactly as monitors.rs `pq10` makes it: its own tables (sRGB → linear,
// the PQ code of each of 16384 steps up to SDR white), its arithmetic in the same order,
// nothing fused (`precise`). Drawn with fullscreen.vert into the panel's size, cut to the
// rects by the scissor.

layout(set = 0, binding = 0) uniform sampler2D uSrc;
// 128×130: rows 0..128 the PQ codes, rows 128..130 the linear values (f32 bits); a u32 in
// each texel's bytes (B, G, R, A low to high).
layout(set = 0, binding = 1) uniform sampler2D uLut;

layout(push_constant) uniform PC {
    ivec2 size; // the frame, upright
    int rot;    // 0, 90, 180, 270
    int hdr;
} pc;

layout(location = 0) out vec4 outColor;

uint word(int i) {
    uvec4 b = uvec4(texelFetch(uLut, ivec2(i % 128, i / 128), 0) * 255.0 + 0.5);
    return b.b | (b.g << 8) | (b.r << 16) | (b.a << 24);
}

float lin(float c) {
    return uintBitsToFloat(word(128 * 128 + int(c * 255.0 + 0.5)));
}

float code(float v) {
    precise float t = clamp(v, 0.0, 1.0) * 16383.0 + 0.5;
    return float(word(int(t)) & 1023u);
}

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    int ow = pc.size.x;
    int oh = pc.size.y;
    ivec2 s;
    if (pc.rot == 90) s = ivec2(p.y, oh - 1 - p.x);
    else if (pc.rot == 180) s = ivec2(ow - 1 - p.x, oh - 1 - p.y);
    else if (pc.rot == 270) s = ivec2(ow - 1 - p.y, p.x);
    else s = p;
    vec3 c = texelFetch(uSrc, s, 0).rgb;
    if (pc.hdr != 0) {
        float r = lin(c.r), g = lin(c.g), b = lin(c.b);
        precise float r2 = 0.6274 * r + 0.3293 * g + 0.0433 * b;
        precise float g2 = 0.0691 * r + 0.9195 * g + 0.0114 * b;
        precise float b2 = 0.0164 * r + 0.0880 * g + 0.8956 * b;
        c = vec3(code(r2), code(g2), code(b2)) / 1023.0;
    }
    outColor = vec4(c, 1.0);
}
