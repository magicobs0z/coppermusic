//! 内嵌着色器源码。D3D11 用 `D3DCompile` 编译 HLSL，GL/GLES 用驱动编译 GLSL。
//!
//! 顶点语义一致：`POSITION(float2)`、`TEXCOORD(float2)`、`COLOR(float4)`、
//! `PARAMS(float4)`、`EXTRA(float2)`、`MISC(float4)`。
//! UI：`params = (中心 x, 中心 y, 圆角, 边框)`，`extra = (半宽, 半高)`。
//! 图片：`params = (圆角, 透明度, 中心 x, 中心 y)`。
//! 玻璃：`params = (中心 x, 中心 y, 圆角, 磨砂)`，`misc = (折射, 加深, 不透明度, 扫光相位)`。

pub const HLSL_UI_VS: &str = r#"
cbuffer Globals : register(b0) {
    float2 viewport;
    float2 pad;
};

struct VSIn {
    float2 pos    : POSITION;
    float2 uv     : TEXCOORD0;
    float4 color  : COLOR0;
    float4 params : TEXCOORD1;
    float2 extra  : TEXCOORD2;
    float4 misc   : TEXCOORD3;
};

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
    float4 misc   : TEXCOORD4;
};

VSOut VSMain(VSIn input) {
    VSOut output;
    float2 ndc = float2(
        input.pos.x / viewport.x * 2.0 - 1.0,
        1.0 - input.pos.y / viewport.y * 2.0
    );
    output.pos = float4(ndc, 0.0, 1.0);
    output.pix = input.pos;
    output.uv = input.uv;
    output.color = input.color;
    output.params = input.params;
    output.extra = input.extra;
    output.misc = input.misc;
    return output;
}
"#;

pub const HLSL_UI_PS: &str = r#"
struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
    float4 misc   : TEXCOORD4;
};

float rounded_box(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float4 PSMain(VSOut input) : SV_TARGET {
    float radius = max(input.params.z, 0.0);
    float2 local = input.pix - input.params.xy;
    float d = rounded_box(local, input.extra, radius);
    float aa = max(fwidth(d), 0.0001);
    float shape = saturate(1.0 - d / aa);
    float fill = shape;
    float border = input.params.w;
    float4 color = input.color;
    if (border > 0.0) {
        // 纯描边：只画内描边环，内部不填充。
        float band = saturate(1.0 - abs(d + border * 0.5) / max(border * 0.5, 0.0001));
        fill = band;
    }
    color.a *= fill;

    // 外阴影（SDF）：misc = (扩散尺寸, 偏移 y, 浓度, 是否只画外侧)。
    float4 shadow = float4(0.0, 0.0, 0.0, 0.0);
    float shadow_size = input.misc.x;
    if (shadow_size > 0.0 && input.misc.z > 0.0) {
        float2 offset = float2(input.uv.x, input.misc.y);
        float sd = rounded_box(local - offset, input.extra, radius);
        float smear = saturate(1.0 - sd / shadow_size);
        smear = smear * smear * (3.0 - 2.0 * smear);
        float outside = lerp(1.0, shape, saturate(input.misc.w));
        shadow.a = smear * input.misc.z * outside;
    }

    float out_alpha = shadow.a + color.a * (1.0 - shadow.a);
    float3 out_rgb = (color.rgb * color.a * (1.0 - shadow.a)) / max(out_alpha, 1e-4);
    return float4(out_rgb, out_alpha);
}
"#;

pub const HLSL_TEXT_PS: &str = r#"
Texture2D atlas : register(t0);
SamplerState linear_sampler : register(s0);

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
};

float4 PSMain(VSOut input) : SV_TARGET {
    float coverage = atlas.Sample(linear_sampler, input.uv).r;
    return float4(input.color.rgb, input.color.a * coverage);
}
"#;

pub const HLSL_TEXTURE_PS: &str = r#"
Texture2D image_tex : register(t0);
SamplerState linear_sampler : register(s0);

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
};

float rounded_box(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float4 PSMain(VSOut input) : SV_TARGET {
    float4 texel = image_tex.Sample(linear_sampler, input.uv);
    float radius = max(input.params.x, 0.0);
    float2 local = input.pix - input.params.zw;
    float d = rounded_box(local, input.extra, radius);
    float aa = max(fwidth(d), 0.0001);
    float mask = saturate(1.0 - d / aa);
    return float4(texel.rgb * input.color.rgb, texel.a * input.color.a * mask);
}
"#;

pub const HLSL_DOWNSAMPLE_PS: &str = r#"
Texture2D source_tex : register(t0);
SamplerState linear_sampler : register(s0);

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
};

float4 PSMain(VSOut input) : SV_TARGET {
    float2 texel = float2(ddx(input.uv.x), ddy(input.uv.y));
    float4 sum = source_tex.Sample(linear_sampler, input.uv) * 4.0;
    sum += source_tex.Sample(linear_sampler, input.uv + float2(-1.0, -1.0) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2( 1.0, -1.0) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2(-1.0,  1.0) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2( 1.0,  1.0) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2( 0.0, -1.5) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2( 0.0,  1.5) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2(-1.5,  0.0) * texel);
    sum += source_tex.Sample(linear_sampler, input.uv + float2( 1.5,  0.0) * texel);
    return sum / 13.0;
}
"#;

pub const HLSL_BLUR_PS: &str = r#"
Texture2D source_tex : register(t0);
SamplerState linear_sampler : register(s0);

cbuffer BlurParams : register(b1) {
    float2 direction;
    float2 texel;
};

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
};

float4 PSMain(VSOut input) : SV_TARGET {
    float2 step = direction * texel;
    float4 sum = source_tex.Sample(linear_sampler, input.uv) * 0.227027;
    sum += source_tex.Sample(linear_sampler, input.uv + step * 1.384615) * 0.316216;
    sum += source_tex.Sample(linear_sampler, input.uv - step * 1.384615) * 0.316216;
    sum += source_tex.Sample(linear_sampler, input.uv + step * 3.230769) * 0.070270;
    sum += source_tex.Sample(linear_sampler, input.uv - step * 3.230769) * 0.070270;
    return sum;
}
"#;

/// 液态玻璃：采样 soft/frost 两级模糊背景，圆角 SDF 裁切，斜面折射 + 色散、
/// 亮度上限 + 饱和度、染色、顶部柔光与镜面边缘高光（参数对齐 DangoMusic）。
///
/// `uv = (亮度上限, 饱和度, 高光强度, -)`，`misc = (折射, 斜面, 色散, 不透明度)`。
pub const HLSL_GLASS_PS: &str = r#"
Texture2D soft_tex : register(t0);
Texture2D frost_tex : register(t1);
SamplerState linear_sampler : register(s0);

cbuffer Globals : register(b0) {
    float2 viewport;
    float time;
    float pad;
};

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
    float4 misc   : TEXCOORD4;
};

float sd_round_box(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float3 backdrop(float2 uv, float frost) {
    float3 soft = soft_tex.Sample(linear_sampler, uv).rgb;
    float3 heavy = frost_tex.Sample(linear_sampler, uv).rgb;
    return lerp(soft, heavy, saturate(frost));
}

float4 PSMain(VSOut input) : SV_TARGET {
    float2 half_size = input.extra;
    float radius = clamp(input.params.z, 0.0, min(half_size.x, half_size.y));
    float2 p = input.pix - input.params.xy;
    float d = sd_round_box(p, half_size, radius);
    float aa = max(fwidth(d), 0.0001);
    float mask = saturate(0.5 - d / (2.0 * aa));
    if (mask <= 0.001) {
        discard;
    }

    // SDF 梯度近似表面法线，用于斜面折射与边缘受光。
    const float e = 1.0;
    float2 g = float2(
        sd_round_box(p + float2(e, 0.0), half_size, radius) - sd_round_box(p - float2(e, 0.0), half_size, radius),
        sd_round_box(p + float2(0.0, e), half_size, radius) - sd_round_box(p - float2(0.0, e), half_size, radius)
    );
    float2 n = length(g) > 1e-5 ? normalize(g) : float2(0.0, 0.0);

    // 斜面：只在边缘附近弯曲，bend 用平方衰减，玻璃才有厚度感。
    float bevel = max(min(input.misc.y, min(half_size.x, half_size.y)), 0.001);
    float t = saturate(-d / bevel);
    float edge = 1.0 - t;
    float bend = edge * edge;

    float2 uv = saturate(input.pix / viewport);
    float2 offset = -n * bend * input.misc.x / viewport;
    float dispersion = input.misc.z;
    float frost = saturate(input.params.w);
    float3 col;
    col.r = backdrop(uv + offset * (1.0 + dispersion), frost).r;
    col.g = backdrop(uv + offset, frost).g;
    col.b = backdrop(uv + offset * (1.0 - dispersion), frost).b;

    // 饱和度提升 + 亮度上限钳制（不是乘法压暗，避免去饱和）。
    float luma = dot(col, float3(0.2126, 0.7152, 0.0722));
    col = max(lerp(luma.xxx, col, max(input.uv.y, 1.0)), 0.0);
    float cap = max(input.uv.x, 0.02);
    luma = dot(col, float3(0.2126, 0.7152, 0.0722));
    if (luma > cap) {
        col *= cap / luma;
    }
    col = lerp(col, input.color.rgb, saturate(input.color.a));

    // 顶部柔光 + 镜面边缘高光。
    float fy = saturate((p.y + half_size.y) / max(half_size.y * 2.0, 1.0));
    col += 0.05 * (1.0 - fy);

    float3 L = normalize(float3(-0.55, -0.83, 0.2));
    float facing = dot(float3(n, 0.4), L);
    float light = max(facing, 0.0) + 0.35 * max(-facing, 0.0);
    float rim = 1.0 - smoothstep(0.0, 1.4, -d);
    float inner = pow(edge, 4.0) * 0.14;
    col += saturate(rim * (0.10 + 0.75 * light) + inner * (0.25 + 0.75 * light));

    return float4(saturate(col), mask * saturate(input.misc.w));
}
"#;

pub const GLSL_330_VS: &str = r#"#version 330 core
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_params;
layout(location = 4) in vec2 a_extra;
layout(location = 5) in vec4 a_misc;

uniform vec2 u_viewport;

out vec2 v_pix;
out vec2 v_uv;
out vec4 v_color;
out vec4 v_params;
out vec2 v_extra;
out vec4 v_misc;

void main() {
    vec2 ndc = vec2(
        a_pos.x / u_viewport.x * 2.0 - 1.0,
        1.0 - a_pos.y / u_viewport.y * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_pix = a_pos;
    v_uv = a_uv;
    v_color = a_color;
    v_params = a_params;
    v_extra = a_extra;
    v_misc = a_misc;
}
"#;

pub const GLSL_330_UI_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
in vec4 v_misc;
out vec4 frag_color;

float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    float radius = max(v_params.z, 0.0);
    vec2 local = v_pix - v_params.xy;
    float d = rounded_box(local, v_extra, radius);
    float aa = max(fwidth(d), 0.0001);
    float shape = clamp(1.0 - d / aa, 0.0, 1.0);
    float fill = shape;
    float border = v_params.w;
    vec4 color = v_color;
    if (border > 0.0) {
        // 纯描边：只画内描边环，内部不填充。
        float band = clamp(1.0 - abs(d + border * 0.5) / max(border * 0.5, 0.0001), 0.0, 1.0);
        fill = band;
    }
    color.a *= fill;

    // 外阴影（SDF）：misc = (扩散尺寸, 偏移 y, 浓度, 是否只画外侧)。
    float shadow_alpha = 0.0;
    if (v_misc.x > 0.0 && v_misc.z > 0.0) {
        vec2 offset = vec2(v_uv.x, v_misc.y);
        float sd = rounded_box(local - offset, v_extra, radius);
        float smear = clamp(1.0 - sd / v_misc.x, 0.0, 1.0);
        smear = smear * smear * (3.0 - 2.0 * smear);
        float outside = mix(1.0, shape, clamp(v_misc.w, 0.0, 1.0));
        shadow_alpha = smear * v_misc.z * outside;
    }

    float out_alpha = shadow_alpha + color.a * (1.0 - shadow_alpha);
    vec3 out_rgb = (color.rgb * color.a * (1.0 - shadow_alpha)) / max(out_alpha, 1e-4);
    frag_color = vec4(out_rgb, out_alpha);
}
"#;

pub const GLSL_330_TEXT_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_atlas;
out vec4 frag_color;

void main() {
    float coverage = texture(u_atlas, v_uv).r;
    frag_color = vec4(v_color.rgb, v_color.a * coverage);
}
"#;

pub const GLSL_330_TEXTURE_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_image;
out vec4 frag_color;

float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec4 texel = texture(u_image, v_uv);
    float radius = max(v_params.x, 0.0);
    vec2 local = v_pix - v_params.zw;
    float d = rounded_box(local, v_extra, radius);
    float aa = max(fwidth(d), 0.0001);
    float mask = clamp(1.0 - d / aa, 0.0, 1.0);
    frag_color = vec4(texel.rgb * v_color.rgb, texel.a * v_color.a * mask);
}
"#;

pub const GLSL_330_DOWNSAMPLE_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_image;
out vec4 frag_color;

void main() {
    vec2 texel = vec2(dFdx(v_uv.x), dFdy(v_uv.y));
    vec4 sum = texture(u_image, v_uv) * 4.0;
    sum += texture(u_image, v_uv + vec2(-1.0, -1.0) * texel);
    sum += texture(u_image, v_uv + vec2( 1.0, -1.0) * texel);
    sum += texture(u_image, v_uv + vec2(-1.0,  1.0) * texel);
    sum += texture(u_image, v_uv + vec2( 1.0,  1.0) * texel);
    sum += texture(u_image, v_uv + vec2( 0.0, -1.5) * texel);
    sum += texture(u_image, v_uv + vec2( 0.0,  1.5) * texel);
    sum += texture(u_image, v_uv + vec2(-1.5,  0.0) * texel);
    sum += texture(u_image, v_uv + vec2( 1.5,  0.0) * texel);
    frag_color = sum / 13.0;
}
"#;

pub const GLSL_330_BLUR_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_image;
uniform vec2 u_direction;
uniform vec2 u_texel;
out vec4 frag_color;

void main() {
    vec2 step = u_direction * u_texel;
    vec4 sum = texture(u_image, v_uv) * 0.227027;
    sum += texture(u_image, v_uv + step * 1.384615) * 0.316216;
    sum += texture(u_image, v_uv - step * 1.384615) * 0.316216;
    sum += texture(u_image, v_uv + step * 3.230769) * 0.070270;
    sum += texture(u_image, v_uv - step * 3.230769) * 0.070270;
    frag_color = sum;
}
"#;

pub const GLSL_330_GLASS_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
in vec4 v_misc;
uniform sampler2D u_soft;
uniform sampler2D u_frost;
uniform vec2 u_viewport;
uniform float u_time;
out vec4 frag_color;

float sd_round_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

vec3 backdrop(vec2 uv, float frost) {
    return mix(texture(u_soft, uv).rgb, texture(u_frost, uv).rgb, clamp(frost, 0.0, 1.0));
}

void main() {
    vec2 half_size = v_extra;
    float radius = clamp(v_params.z, 0.0, min(half_size.x, half_size.y));
    vec2 p = v_pix - v_params.xy;
    float d = sd_round_box(p, half_size, radius);
    float aa = max(fwidth(d), 0.0001);
    float mask = clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
    if (mask <= 0.001) discard;

    const float e = 1.0;
    vec2 g = vec2(
        sd_round_box(p + vec2(e, 0.0), half_size, radius) - sd_round_box(p - vec2(e, 0.0), half_size, radius),
        sd_round_box(p + vec2(0.0, e), half_size, radius) - sd_round_box(p - vec2(0.0, e), half_size, radius)
    );
    vec2 n = length(g) > 1e-5 ? normalize(g) : vec2(0.0);

    float bevel = max(min(v_misc.y, min(half_size.x, half_size.y)), 0.001);
    float t = clamp(-d / bevel, 0.0, 1.0);
    float edge = 1.0 - t;
    float bend = edge * edge;

    vec2 uv = clamp(v_pix / u_viewport, vec2(0.0), vec2(1.0));
    vec2 offset = -n * bend * v_misc.x / u_viewport;
    float dispersion = v_misc.z;
    float frost = clamp(v_params.w, 0.0, 1.0);
    vec3 col;
    col.r = backdrop(uv + offset * (1.0 + dispersion), frost).r;
    col.g = backdrop(uv + offset, frost).g;
    col.b = backdrop(uv + offset * (1.0 - dispersion), frost).b;

    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = max(mix(vec3(luma), col, max(v_uv.y, 1.0)), 0.0);
    float cap = max(v_uv.x, 0.02);
    luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    if (luma > cap) col *= cap / luma;
    col = mix(col, v_color.rgb, clamp(v_color.a, 0.0, 1.0));

    float fy = clamp((p.y + half_size.y) / max(half_size.y * 2.0, 1.0), 0.0, 1.0);
    col += vec3(0.05 * (1.0 - fy));

    vec3 L = normalize(vec3(-0.55, -0.83, 0.2));
    float facing = dot(vec3(n, 0.4), L);
    float light = max(facing, 0.0) + 0.35 * max(-facing, 0.0);
    float rim = 1.0 - smoothstep(0.0, 1.4, -d);
    float inner = pow(edge, 4.0) * 0.14;
    col += vec3(clamp(rim * (0.10 + 0.75 * light) + inner * (0.25 + 0.75 * light), 0.0, 1.0));

    frag_color = vec4(clamp(col, 0.0, 1.0), mask * clamp(v_misc.w, 0.0, 1.0));
}
"#;

pub const GLSL_ES300_GLASS_FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
in vec4 v_misc;
uniform sampler2D u_soft;
uniform sampler2D u_frost;
uniform vec2 u_viewport;
uniform float u_time;
out vec4 frag_color;

float sd_round_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

vec3 backdrop(vec2 uv, float frost) {
    return mix(texture(u_soft, uv).rgb, texture(u_frost, uv).rgb, clamp(frost, 0.0, 1.0));
}

void main() {
    vec2 half_size = v_extra;
    float radius = clamp(v_params.z, 0.0, min(half_size.x, half_size.y));
    vec2 p = v_pix - v_params.xy;
    float d = sd_round_box(p, half_size, radius);
    float aa = max(fwidth(d), 0.0001);
    float mask = clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
    if (mask <= 0.001) discard;

    const float e = 1.0;
    vec2 g = vec2(
        sd_round_box(p + vec2(e, 0.0), half_size, radius) - sd_round_box(p - vec2(e, 0.0), half_size, radius),
        sd_round_box(p + vec2(0.0, e), half_size, radius) - sd_round_box(p - vec2(0.0, e), half_size, radius)
    );
    vec2 n = length(g) > 1e-5 ? normalize(g) : vec2(0.0);

    float bevel = max(min(v_misc.y, min(half_size.x, half_size.y)), 0.001);
    float t = clamp(-d / bevel, 0.0, 1.0);
    float edge = 1.0 - t;
    float bend = edge * edge;

    vec2 uv = clamp(v_pix / u_viewport, vec2(0.0), vec2(1.0));
    vec2 offset = -n * bend * v_misc.x / u_viewport;
    float dispersion = v_misc.z;
    float frost = clamp(v_params.w, 0.0, 1.0);
    vec3 col;
    col.r = backdrop(uv + offset * (1.0 + dispersion), frost).r;
    col.g = backdrop(uv + offset, frost).g;
    col.b = backdrop(uv + offset * (1.0 - dispersion), frost).b;

    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = max(mix(vec3(luma), col, max(v_uv.y, 1.0)), 0.0);
    float cap = max(v_uv.x, 0.02);
    luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    if (luma > cap) col *= cap / luma;
    col = mix(col, v_color.rgb, clamp(v_color.a, 0.0, 1.0));

    float fy = clamp((p.y + half_size.y) / max(half_size.y * 2.0, 1.0), 0.0, 1.0);
    col += vec3(0.05 * (1.0 - fy));

    vec3 L = normalize(vec3(-0.55, -0.83, 0.2));
    float facing = dot(vec3(n, 0.4), L);
    float light = max(facing, 0.0) + 0.35 * max(-facing, 0.0);
    float rim = 1.0 - smoothstep(0.0, 1.4, -d);
    float inner = pow(edge, 4.0) * 0.14;
    col += vec3(clamp(rim * (0.10 + 0.75 * light) + inner * (0.25 + 0.75 * light), 0.0, 1.0));

    frag_color = vec4(clamp(col, 0.0, 1.0), mask * clamp(v_misc.w, 0.0, 1.0));
}
"#;

pub const GLSL_ES300_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_params;
layout(location = 4) in vec2 a_extra;
layout(location = 5) in vec4 a_misc;
uniform vec2 u_viewport;
out vec2 v_pix;
out vec2 v_uv;
out vec4 v_color;
out vec4 v_params;
out vec2 v_extra;
out vec4 v_misc;
void main() {
    vec2 ndc = vec2(a_pos.x / u_viewport.x * 2.0 - 1.0, 1.0 - a_pos.y / u_viewport.y * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_pix = a_pos;
    v_uv = a_uv;
    v_color = a_color;
    v_params = a_params;
    v_extra = a_extra;
    v_misc = a_misc;
}
"#;

pub const GLSL_ES300_UI_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
in vec4 v_misc;
out vec4 frag_color;
float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
void main() {
    float radius = max(v_params.z, 0.0);
    vec2 local = v_pix - v_params.xy;
    float d = rounded_box(local, v_extra, radius);
    float aa = max(fwidth(d), 0.0001);
    float shape = clamp(1.0 - d / aa, 0.0, 1.0);
    float fill = shape;
    float border = v_params.w;
    vec4 color = v_color;
    if (border > 0.0) {
        // 纯描边：只画内描边环，内部不填充。
        float band = clamp(1.0 - abs(d + border * 0.5) / max(border * 0.5, 0.0001), 0.0, 1.0);
        fill = band;
    }
    color.a *= fill;

    // 外阴影（SDF）：misc = (扩散尺寸, 偏移 y, 浓度, 是否只画外侧)。
    float shadow_alpha = 0.0;
    if (v_misc.x > 0.0 && v_misc.z > 0.0) {
        vec2 offset = vec2(v_uv.x, v_misc.y);
        float sd = rounded_box(local - offset, v_extra, radius);
        float smear = clamp(1.0 - sd / v_misc.x, 0.0, 1.0);
        smear = smear * smear * (3.0 - 2.0 * smear);
        float outside = mix(1.0, shape, clamp(v_misc.w, 0.0, 1.0));
        shadow_alpha = smear * v_misc.z * outside;
    }

    float out_alpha = shadow_alpha + color.a * (1.0 - shadow_alpha);
    vec3 out_rgb = (color.rgb * color.a * (1.0 - shadow_alpha)) / max(out_alpha, 1e-4);
    frag_color = vec4(out_rgb, out_alpha);
}
"#;

pub const GLSL_ES300_TEXT_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_atlas;
out vec4 frag_color;
void main() {
    float coverage = texture(u_atlas, v_uv).r;
    frag_color = vec4(v_color.rgb, v_color.a * coverage);
}
"#;

pub const GLSL_ES300_TEXTURE_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_image;
out vec4 frag_color;
void main() {
    vec4 texel = texture(u_image, v_uv);
    frag_color = vec4(texel.rgb * v_color.rgb, texel.a * v_color.a);
}
"#;

pub const GLSL_ES300_BLUR_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
uniform sampler2D u_image;
uniform vec2 u_direction;
uniform vec2 u_texel;
out vec4 frag_color;
void main() {
    vec2 step = u_direction * u_texel;
    vec4 sum = texture(u_image, v_uv) * 0.227027;
    sum += texture(u_image, v_uv + step * 1.384615) * 0.316216;
    sum += texture(u_image, v_uv - step * 1.384615) * 0.316216;
    sum += texture(u_image, v_uv + step * 3.230769) * 0.070270;
    sum += texture(u_image, v_uv - step * 3.230769) * 0.070270;
    frag_color = sum;
}
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderStage {
    Vertex,
    Pixel,
}

#[derive(Debug, Clone, Copy)]
pub struct ShaderSource {
    pub name: &'static str,
    pub stage: ShaderStage,
    pub hlsl: &'static str,
    pub glsl330: Option<&'static str>,
    pub glsl_es300: Option<&'static str>,
}

pub const SHADERS: &[ShaderSource] = &[
    ShaderSource {
        name: "ui.vs",
        stage: ShaderStage::Vertex,
        hlsl: HLSL_UI_VS,
        glsl330: Some(GLSL_330_VS),
        glsl_es300: Some(GLSL_ES300_VS),
    },
    ShaderSource {
        name: "ui.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_UI_PS,
        glsl330: Some(GLSL_330_UI_FS),
        glsl_es300: Some(GLSL_ES300_UI_FS),
    },
    ShaderSource {
        name: "text.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_TEXT_PS,
        glsl330: Some(GLSL_330_TEXT_FS),
        glsl_es300: Some(GLSL_ES300_TEXT_FS),
    },
    ShaderSource {
        name: "texture.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_TEXTURE_PS,
        glsl330: Some(GLSL_330_TEXTURE_FS),
        glsl_es300: Some(GLSL_ES300_TEXTURE_FS),
    },
    ShaderSource {
        name: "downsample.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_DOWNSAMPLE_PS,
        glsl330: Some(GLSL_330_DOWNSAMPLE_FS),
        glsl_es300: None,
    },
    ShaderSource {
        name: "blur.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_BLUR_PS,
        glsl330: Some(GLSL_330_BLUR_FS),
        glsl_es300: Some(GLSL_ES300_BLUR_FS),
    },
    ShaderSource {
        name: "glass.ps",
        stage: ShaderStage::Pixel,
        hlsl: HLSL_GLASS_PS,
        glsl330: Some(GLSL_330_GLASS_FS),
        glsl_es300: Some(GLSL_ES300_GLASS_FS),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shader_has_an_entry_point() {
        for shader in SHADERS {
            match shader.stage {
                ShaderStage::Vertex => {
                    assert!(
                        shader.hlsl.contains("VSMain"),
                        "{} 缺少 HLSL 顶点入口",
                        shader.name
                    );
                    assert!(
                        shader
                            .glsl330
                            .is_none_or(|source| source.contains("void main")),
                        "{} 缺少 GLSL 入口",
                        shader.name
                    );
                }
                ShaderStage::Pixel => {
                    assert!(
                        shader.hlsl.contains("PSMain"),
                        "{} 缺少 HLSL 像素入口",
                        shader.name
                    );
                }
            }
        }
    }

    #[test]
    fn glsl_versions_are_explicit() {
        for shader in SHADERS {
            if let Some(source) = shader.glsl330 {
                assert!(source.starts_with("#version 330"));
            }
            if let Some(source) = shader.glsl_es300 {
                assert!(source.starts_with("#version 300 es"));
                assert!(source.contains("precision"));
            }
        }
    }
}
