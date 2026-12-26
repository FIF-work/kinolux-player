//!PARAM lum_cinema_str
//!DESC Cinema Warm Tone Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Cinema Tone
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_cinema_str 0 >

vec4 hook() {
    vec4 px = HOOKED_texOff(vec2(0.0, 0.0));
    vec3 base = max(px.rgb, vec3(0.0));
    vec3 hdrExcess = max(base - vec3(1.0), vec3(0.0));
    vec3 sdr = min(base, vec3(1.0));
    vec3 sCurve = sdr * sdr * (3.0 - 2.0 * sdr);
    vec3 graded = mix(sdr, sCurve, clamp(0.24 * lum_cinema_str, 0.0, 0.65)) + hdrExcess;
    vec3 warm = vec3(1.0 + 0.022 * lum_cinema_str, 1.0, 1.0 - 0.018 * lum_cinema_str);
    return vec4(max(graded * warm, vec3(0.0)), px.a);
}
