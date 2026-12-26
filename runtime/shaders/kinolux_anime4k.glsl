//!PARAM lum_a4k_push
//!DESC Anime4K Edge Push Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 1.5
0.55

//!PARAM lum_a4k_thin
//!DESC Anime4K Line Thin Strength
//!TYPE float
//!MINIMUM 0.0
//!MAXIMUM 1.5
0.35

//!DESC Kinolux Anime4K Gradient
//!HOOK MAIN
//!BIND HOOKED
//!WHEN lum_a4k_push lum_a4k_thin + 0 >
//!SAVE LUM_A4K_GRAD
//!COMPONENTS 2

float get_luma(vec3 rgb) {
    return dot(rgb, vec3(0.2126, 0.7152, 0.0722));
}

vec4 hook() {
    float lC  = get_luma(HOOKED_texOff(vec2( 0.0,  0.0)).rgb);
    float lNW = get_luma(HOOKED_texOff(vec2(-1.0, -1.0)).rgb);
    float lN  = get_luma(HOOKED_texOff(vec2( 0.0, -1.0)).rgb);
    float lNE = get_luma(HOOKED_texOff(vec2( 1.0, -1.0)).rgb);
    float lW  = get_luma(HOOKED_texOff(vec2(-1.0,  0.0)).rgb);
    float lE  = get_luma(HOOKED_texOff(vec2( 1.0,  0.0)).rgb);
    float lSW = get_luma(HOOKED_texOff(vec2(-1.0,  1.0)).rgb);
    float lS  = get_luma(HOOKED_texOff(vec2( 0.0,  1.0)).rgb);
    float lSE = get_luma(HOOKED_texOff(vec2( 1.0,  1.0)).rgb);

    float gx = (lNE + 2.0 * lE + lSE) - (lNW + 2.0 * lW + lSW);
    float gy = (lSW + 2.0 * lS + lSE) - (lNW + 2.0 * lN + lNE);
    float grad = clamp(sqrt(gx * gx + gy * gy) * 0.5, 0.0, 1.0);
    return vec4(grad, lC, 0.0, 1.0);
}

//!DESC Kinolux Anime4K Thin & Restore
//!HOOK MAIN
//!BIND HOOKED
//!BIND LUM_A4K_GRAD
//!WHEN lum_a4k_push lum_a4k_thin + 0 >

vec4 hook() {
    vec4 cc = HOOKED_texOff(vec2( 0.0,  0.0));
    vec4 cN = HOOKED_texOff(vec2( 0.0, -1.0));
    vec4 cS = HOOKED_texOff(vec2( 0.0,  1.0));
    vec4 cW = HOOKED_texOff(vec2(-1.0,  0.0));
    vec4 cE = HOOKED_texOff(vec2( 1.0,  0.0));
    vec4 cNW = HOOKED_texOff(vec2(-1.0, -1.0));
    vec4 cNE = HOOKED_texOff(vec2( 1.0, -1.0));
    vec4 cSW = HOOKED_texOff(vec2(-1.0,  1.0));
    vec4 cSE = HOOKED_texOff(vec2( 1.0,  1.0));

    vec2 gC  = LUM_A4K_GRAD_texOff(vec2( 0.0,  0.0)).rg;
    vec2 gN  = LUM_A4K_GRAD_texOff(vec2( 0.0, -1.0)).rg;
    vec2 gS  = LUM_A4K_GRAD_texOff(vec2( 0.0,  1.0)).rg;
    vec2 gW  = LUM_A4K_GRAD_texOff(vec2(-1.0,  0.0)).rg;
    vec2 gE  = LUM_A4K_GRAD_texOff(vec2( 1.0,  0.0)).rg;
    vec2 gNW = LUM_A4K_GRAD_texOff(vec2(-1.0, -1.0)).rg;
    vec2 gNE = LUM_A4K_GRAD_texOff(vec2( 1.0, -1.0)).rg;
    vec2 gSW = LUM_A4K_GRAD_texOff(vec2(-1.0,  1.0)).rg;
    vec2 gSE = LUM_A4K_GRAD_texOff(vec2( 1.0,  1.0)).rg;

    vec3 lightest = cc.rgb;
    float lightL = gC.g;
    if (gN.g > lightL && gS.g < gC.g) { lightest = cN.rgb; lightL = gN.g; }
    if (gS.g > lightL && gN.g < gC.g) { lightest = cS.rgb; lightL = gS.g; }
    if (gW.g > lightL && gE.g < gC.g) { lightest = cW.rgb; lightL = gW.g; }
    if (gE.g > lightL && gW.g < gC.g) { lightest = cE.rgb; lightL = gE.g; }
    float thinMask = smoothstep(0.05, 0.25, gC.r);
    vec3 thinned = mix(cc.rgb, lightest, clamp(lum_a4k_thin * thinMask * 0.45, 0.0, 1.0));

    float maxG = gC.r;
    vec3 target = thinned;
    if (gN.r  > maxG) { maxG = gN.r;  target = cN.rgb; }
    if (gS.r  > maxG) { maxG = gS.r;  target = cS.rgb; }
    if (gW.r  > maxG) { maxG = gW.r;  target = cW.rgb; }
    if (gE.r  > maxG) { maxG = gE.r;  target = cE.rgb; }
    if (gNW.r > maxG) { maxG = gNW.r; target = cNW.rgb; }
    if (gNE.r > maxG) { maxG = gNE.r; target = cNE.rgb; }
    if (gSW.r > maxG) { maxG = gSW.r; target = cSW.rgb; }
    if (gSE.r > maxG) { maxG = gSE.r; target = cSE.rgb; }

    float pushMask = smoothstep(0.04, 0.28, maxG - gC.r);
    vec3 pushed = mix(thinned, target, clamp(lum_a4k_push * pushMask, 0.0, 1.0));

    vec3 loCard = min(min(cN.rgb, cS.rgb), min(cW.rgb, cE.rgb));
    vec3 hiCard = max(max(cN.rgb, cS.rgb), max(cW.rgb, cE.rgb));
    vec3 loDiag = min(min(cNW.rgb, cNE.rgb), min(cSW.rgb, cSE.rgb));
    vec3 hiDiag = max(max(cNW.rgb, cNE.rgb), max(cSW.rgb, cSE.rgb));
    vec3 lo = min(cc.rgb, min(loCard, loDiag));
    vec3 hi = max(cc.rgb, max(hiCard, hiDiag));
    return vec4(max(clamp(pushed, lo, hi), vec3(0.0)), cc.a);
}
