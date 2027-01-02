#version 450
// Frosted glass, the last step: the blurred backdrop, a little more saturated and brighter,
// under a tint, cut to a rounded box. Taken from shaders/liquify/ui.frag (kind 2) without the
// refraction, rim, shadow and border. Output is premultiplied (blend ONE, ONE_MINUS_SRC_ALPHA).
//
// The whole frosted glass, per panel (sigma: the blur wanted, physical px; 70 by default):
//   1. Copy what is already drawn under the panel, with a margin of 3 sigma around it, and
//      halve it `level` times (linear blits, a mip chain):
//          level = max(1, floor(log2(sigma / 4)))
//   2. blur.frag with dir (1, 0) over that level, then with dir (0, 1) over the result, both
//      at the level's size, linear sampler, clamp to edge. In the level's texels:
//          s      = sigma / 2^level
//          sigma  = sqrt(max(s * s - 0.25, 0.25))   (the mip chain blurs a little by itself)
//          radius = min(ceil(3 * sigma), 48)
//   3. This shader over the frame, reading that result with a linear sampler.
// Steps 2 and 3 are drawn with fullscreen.vert, cut to the panel by the scissor.

layout(set = 0, binding = 0) uniform sampler2D uBlurred; // step 2's result, covers the screen

layout(push_constant) uniform PC {
    vec4 tint;     // straight alpha; the desktop's panels: (18/255, 18/255, 22/255, 0.55)
    vec2 screen;   // px
    vec2 center;   // the panel, px
    vec2 halfSize; // px
    float radius;  // corners, px (0: square)
} pc;

layout(location = 0) out vec4 outColor;

const float GLASS_SAT = 1.2;
const float GLASS_BRIGHT = 1.02;

float sdRoundedBox(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
    vec2 px = gl_FragCoord.xy;
    float cov = clamp(0.5 - sdRoundedBox(px - pc.center, pc.halfSize, pc.radius), 0.0, 1.0);
    if (cov <= 0.0) discard;
    vec3 c = textureLod(uBlurred, px / pc.screen, 0.0).rgb;
    float lum = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = clamp((lum + (c - lum) * GLASS_SAT) * GLASS_BRIGHT, 0.0, 1.0);
    outColor = vec4(mix(c, pc.tint.rgb, pc.tint.a), 1.0) * cov;
}
