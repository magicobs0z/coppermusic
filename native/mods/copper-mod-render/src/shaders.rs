//! 内嵌着色器源码。D3D11 用 `D3DCompile` 编译 HLSL，GL/GLES 用驱动编译 GLSL。
//!
//! 顶点语义一致：`POSITION(float2)`、`TEXCOORD(float2)`、`COLOR(float4)`、
//! `PARAMS(float4)`、`EXTRA(float2)`。
//! UI：`params = (中心 x, 中心 y, 圆角, 边框)`，`extra = (半宽, 半高)`。
//! 图片：`params = (圆角, 透明度, 中心 x, 中心 y)`。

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
};

struct VSOut {
    float4 pos    : SV_POSITION;
    float2 pix    : TEXCOORD0;
    float2 uv     : TEXCOORD1;
    float4 color  : COLOR0;
    float4 params : TEXCOORD2;
    float2 extra  : TEXCOORD3;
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
    float fill = saturate(1.0 - d / aa);
    float border = input.params.w;
    float4 color = input.color;
    if (border > 0.0) {
        float band = saturate(1.0 - abs(d + border * 0.5) / max(border * 0.5, 0.0001));
        fill = max(fill * 0.35, band);
    }
    color.a *= fill;
    return color;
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

pub const GLSL_330_VS: &str = r#"#version 330 core
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_params;
layout(location = 4) in vec2 a_extra;

uniform vec2 u_viewport;

out vec2 v_pix;
out vec2 v_uv;
out vec4 v_color;
out vec4 v_params;
out vec2 v_extra;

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
}
"#;

pub const GLSL_330_UI_FS: &str = r#"#version 330 core
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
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
    float fill = clamp(1.0 - d / aa, 0.0, 1.0);
    float border = v_params.w;
    if (border > 0.0) {
        float band = clamp(1.0 - abs(d + border * 0.5) / max(border * 0.5, 0.0001), 0.0, 1.0);
        fill = max(fill * 0.35, band);
    }
    frag_color = vec4(v_color.rgb, v_color.a * fill);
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

pub const GLSL_ES300_VS: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in vec4 a_params;
layout(location = 4) in vec2 a_extra;
uniform vec2 u_viewport;
out vec2 v_pix;
out vec2 v_uv;
out vec4 v_color;
out vec4 v_params;
out vec2 v_extra;
void main() {
    vec2 ndc = vec2(a_pos.x / u_viewport.x * 2.0 - 1.0, 1.0 - a_pos.y / u_viewport.y * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_pix = a_pos;
    v_uv = a_uv;
    v_color = a_color;
    v_params = a_params;
    v_extra = a_extra;
}
"#;

pub const GLSL_ES300_UI_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_pix;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_params;
in vec2 v_extra;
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
    frag_color = vec4(v_color.rgb, v_color.a * clamp(1.0 - d / aa, 0.0, 1.0));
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
