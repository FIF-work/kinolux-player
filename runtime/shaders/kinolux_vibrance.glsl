//!PARAM lum_vibrance_str
//!DESC Natural Vibrance Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Natural Vibrance
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_vibrance_str 0 >

vec4 hook() {
    vec4 px = HOOKED_texOff(vec2(0.0, 0.0));
    vec3 c = max(px.rgb, vec3(0.0));
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    float mx = max(c.r, max(c.g, c.b));
    float mn = min(c.r, min(c.g, c.b));
    float sat = mx - mn;
    float lowSatGuard = smoothstep(0.01, 0.08, sat);
    float amount = 0.42 * lum_vibrance_str * (1.0 - clamp(sat, 0.0, 1.0)) * lowSatGuard;
    vec3 outColor = mix(vec3(luma), c, 1.0 + amount);
    return vec4(max(outColor, vec3(0.0)), px.a);
}
