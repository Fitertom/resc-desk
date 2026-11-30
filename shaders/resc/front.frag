#version 450
#extension GL_GOOGLE_include_directive : require
// A surfacing window's front (surfacing.rs), as the approved web prototype draws it: over the
// copy of the screen under it (the window's picture again inside the front, what still covers
// it outside), inside the front a band where the picture bends toward the front with a light
// veil, a highlight and a thin line on the front; ahead of it, a ripple bending what is there.
// No rims of a glass card. glass.vert's quad (the front plus GLASS_MARGIN).
//
// PC (common.glsl's block, read our way): center, halfSize, radius: the front; thickness: the
// band's width; bezel: its bend; ior: the ripple's width; blur: its bend; spec: the glass's
// strength (0..1); region: the window's frame (x0, y0, x1, y1), nothing outside it.
#define NEEDS_BACKGROUND
#include "common.glsl"

layout(location = 0) out vec4 outColor;

float front(vec2 px) {
    return sdRoundedRect(px - pc.center, pc.halfSize, pc.radius);
}

vec3 under(vec2 px) {
    return textureLod(uBg, px / pc.screen, 0.0).rgb;
}

void main() {
    vec2 px = gl_FragCoord.xy;
    if (px.x < pc.region.x || px.y < pc.region.y || px.x > pc.region.z || px.y > pc.region.w) discard;
    float band = max(pc.thickness, 1.0);
    float ripple = max(pc.ior, 1.0);
    float m = front(px);
    if (m > ripple || m < -band) discard;
    float e = pc.scale;
    vec2 n = normalize(vec2(front(px + vec2(e, 0.0)) - m, front(px + vec2(0.0, e)) - m) + 1e-6);
    vec3 c;
    if (m < 0.0) {
        float t = clamp(1.0 + m / band, 0.0, 1.0);   // 1 at the front, 0 a band's width in
        c = under(px + n * pc.bezel * t * t);
        float spec = pow(max(dot(n, normalize(vec2(-0.55, -0.85))), 0.0), 2.0);
        c += vec3(1.0) * (0.10 * t * t + 0.35 * spec * pow(t, 6.0)) * pc.spec;
        c += vec3(1.0) * 0.5 * smoothstep(1.6 * e, 0.0, abs(m + 0.8 * e)) * pc.spec;
    } else {
        float a = clamp(1.0 - m / ripple, 0.0, 1.0);
        c = under(px - n * pc.blur * a * a);
    }
    outColor = vec4(c, 1.0);
}
