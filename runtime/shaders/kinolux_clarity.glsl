//!PARAM lum_clarity_str
//!DESC Detail Clarity Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Detail Clarity
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_clarity_str 0 >

vec4 hook() {
    vec4 px = HOOKED_texOff(vec2(0.0, 0.0));
    vec3 c = max(px.rgb, vec3(0.0));
    vec3 blur = (
        HOOKED_texOff(vec2(-2.2,  0.0)).rgb +
        HOOKED_texOff(vec2( 2.2,  0.0)).rgb +
        HOOKED_texOff(vec2( 0.0, -2.2)).rgb +
        HOOKED_texOff(vec2( 0.0,  2.2)).rgb +
        HOOKED_texOff(vec2(-1.6, -1.6)).rgb +
        HOOKED_texOff(vec2( 1.6, -1.6)).rgb +
        HOOKED_texOff(vec2(-1.6,  1.6)).rgb +
        HOOKED_texOff(vec2( 1.6,  1.6)).rgb
    ) * 0.125;
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    float mask = smoothstep(0.03, 0.18, luma) * (1.0 - smoothstep(0.84, 0.98, luma));
    vec3 detail = (c - blur) * (0.68 * lum_clarity_str * mask);
    return vec4(max(c + detail, vec3(0.0)), px.a);
}
