//!PARAM lum_anime_str
//!DESC Anime Edge Clarity Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Anime Edge Clarity
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_anime_str 0 >

float get_luma(vec3 rgb) {
    return dot(rgb, vec3(0.2126, 0.7152, 0.0722));
}

vec4 hook() {
    vec4 center = HOOKED_texOff(vec2(0.0, 0.0));
    float lC = get_luma(center.rgb);
    float lN = get_luma(HOOKED_texOff(vec2( 0.0, -1.0)).rgb);
    float lS = get_luma(HOOKED_texOff(vec2( 0.0,  1.0)).rgb);
    float lW = get_luma(HOOKED_texOff(vec2(-1.0,  0.0)).rgb);
    float lE = get_luma(HOOKED_texOff(vec2( 1.0,  0.0)).rgb);

    float avg = 0.25 * (lN + lS + lW + lE);
    float diff = lC - avg;
    float edgeMag = abs(lN - lS) + abs(lW - lE);

    float mask = smoothstep(0.025, 0.14, edgeMag);
    float lim = 0.08 * max(lum_anime_str, 0.1);
    float delta = clamp(diff * 0.85 * lum_anime_str * mask, -lim, lim);
    float lineDark = smoothstep(0.05, 0.22, avg - lC) * (0.045 * lum_anime_str) * mask;
    return vec4(max(center.rgb + vec3(delta - lineDark), vec3(0.0)), center.a);
}
