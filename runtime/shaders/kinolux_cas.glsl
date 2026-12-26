//!PARAM lum_cas_str
//!DESC CAS Sharpen Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux CAS Sharpening
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_cas_str 0 >

vec4 hook() {
    vec4 centerPx = HOOKED_texOff(vec2(0.0, 0.0));
    vec3 a = HOOKED_texOff(vec2( 0.0, -1.0)).rgb;
    vec3 b = HOOKED_texOff(vec2(-1.0,  0.0)).rgb;
    vec3 c = centerPx.rgb;
    vec3 d = HOOKED_texOff(vec2( 1.0,  0.0)).rgb;
    vec3 e = HOOKED_texOff(vec2( 0.0,  1.0)).rgb;

    vec3 mnRGB = min(min(min(a, b), min(c, d)), e);
    vec3 mxRGB = max(max(max(a, b), max(c, d)), e);

    vec3 ampRGB = clamp(min(mnRGB, max(2.0 - mxRGB, vec3(0.0))) / max(mxRGB, vec3(1e-5)), 0.0, 1.0);
    ampRGB = sqrt(ampRGB);

    float peak = -1.0 / mix(8.0, 5.0, clamp(0.88 * lum_cas_str * 0.65, 0.0, 1.0));
    vec3 wRGB = ampRGB * peak;
    vec3 cas = ((a + b + d + e) * wRGB + c) / (1.0 + 4.0 * wRGB);

    vec3 wideBlur = (
        HOOKED_texOff(vec2(-1.8,  0.0)).rgb +
        HOOKED_texOff(vec2( 1.8,  0.0)).rgb +
        HOOKED_texOff(vec2( 0.0, -1.8)).rgb +
        HOOKED_texOff(vec2( 0.0,  1.8)).rgb
    ) * 0.25;
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    float guard = smoothstep(0.02, 0.14, luma) * (1.0 - smoothstep(0.86, 0.99, luma));
    vec3 outColor = clamp(cas + (c - wideBlur) * (0.30 * lum_cas_str * guard), mnRGB, mxRGB);
    return vec4(max(outColor, vec3(0.0)), centerPx.a);
}
