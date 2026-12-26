//!PARAM lum_adap_str
//!DESC Adaptive Sharpen Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 2.0
1.0

//!DESC Kinolux Adaptive Sharpen
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_adap_str 0 >

float luma(vec3 rgb) {
    return dot(rgb, vec3(0.2126, 0.7152, 0.0722));
}

float soft_lim(float v, float s) {
    return v / (1.0 + abs(v) / max(s, 1e-4));
}

vec4 hook() {
    vec4 c0 = HOOKED_texOff(vec2( 0.0,  0.0));
    float p0 = luma(c0.rgb);

    float n  = luma(HOOKED_texOff(vec2( 0.0, -1.0)).rgb);
    float s  = luma(HOOKED_texOff(vec2( 0.0,  1.0)).rgb);
    float w  = luma(HOOKED_texOff(vec2(-1.0,  0.0)).rgb);
    float e  = luma(HOOKED_texOff(vec2( 1.0,  0.0)).rgb);

    float nw = luma(HOOKED_texOff(vec2(-1.0, -1.0)).rgb);
    float ne = luma(HOOKED_texOff(vec2( 1.0, -1.0)).rgb);
    float sw = luma(HOOKED_texOff(vec2(-1.0,  1.0)).rgb);
    float se = luma(HOOKED_texOff(vec2( 1.0,  1.0)).rgb);

    float n2 = luma(HOOKED_texOff(vec2( 0.0, -2.0)).rgb);
    float s2 = luma(HOOKED_texOff(vec2( 0.0,  2.0)).rgb);
    float w2 = luma(HOOKED_texOff(vec2(-2.0,  0.0)).rgb);
    float e2 = luma(HOOKED_texOff(vec2( 2.0,  0.0)).rgb);

    float blur = (p0 * 4.0 + (n + s + w + e) * 2.0 + (nw + ne + sw + se)) * (1.0 / 16.0);
    float sharp_diff = p0 - blur;

    float gx = (ne + 2.0 * e + se) - (nw + 2.0 * w + sw);
    float gy = (sw + 2.0 * s + se) - (nw + 2.0 * n + ne);
    float edge = sqrt(gx * gx + gy * gy);

    float edge_wide = abs(n2 - s2) + abs(w2 - e2);
    float weight = smoothstep(0.015, 0.10, edge) * (1.0 - 0.35 * smoothstep(0.25, 0.85, edge_wide));

    float min_l = min(min(min(n, s), min(w, e)), min(min(nw, ne), min(sw, se)));
    float max_l = max(max(max(n, s), max(w, e)), max(max(nw, ne), max(sw, se)));
    min_l = min(min_l, p0);
    max_l = max(max_l, p0);

    float delta = sharp_diff * (0.85 * 2.4 * weight * lum_adap_str);
    float upper = (max_l - p0) + 0.015 + 0.012 * lum_adap_str;
    float lower = (p0 - min_l) + 0.018 + 0.012 * lum_adap_str;
    if (delta > 0.0) {
        delta = soft_lim(delta, upper);
    } else {
        delta = soft_lim(delta, lower);
    }

    return vec4(max(c0.rgb + vec3(delta), vec3(0.0)), c0.a);
}
