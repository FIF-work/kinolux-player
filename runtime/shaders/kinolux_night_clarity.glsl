//!PARAM lum_night_str
//!DESC Night Shadow Lift Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Night Clarity
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_night_str 0 >

vec4 hook() {
    vec4 px = HOOKED_texOff(vec2(0.0, 0.0));
    vec3 c = max(px.rgb, vec3(0.0));
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    float blackAnchor = smoothstep(0.0, 0.06, luma);
    float shadowMask = (1.0 - smoothstep(0.05, 0.55, luma)) * blackAnchor;
    float lift = 0.08 * lum_night_str * shadowMask;
    return vec4(max(c + vec3(lift), vec3(0.0)), px.a);
}
