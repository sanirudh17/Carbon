// Liquid glass, run over what lies under the floating pills and menus. Inside each one the picture
// bends towards the rim, splits a little into colours there, softens, and the rim catches the light.
// params: 0 (count, bevel, depth, split)  1 (softness, light, _, _)  then per glass: rect, (radius, _, _, _)

fn edge(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
fn see(p: vec2<f32>) -> vec4<f32> { return rune_sample(p / u_rune.size); }
fn soft(p: vec2<f32>, by: f32) -> vec4<f32> {
    var sum = see(p) * 0.5;
    var weight = 0.5;
    for (var k = 0; k < 28; k++) {
        let f = (f32(k) + 0.5) / 28.0;
        let a = f32(k) * 2.39996;
        let w = exp(-2.2 * f);
        sum += see(p + vec2<f32>(cos(a), sin(a)) * sqrt(f) * by) * w;
        weight += w;
    }
    return sum / weight;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let p = in.uv * u_rune.size;
    let shape = u_rune.params[0];
    let look = u_rune.params[1];
    var out = rune_sample(in.uv);
    for (var n = 0; n < i32(shape.x); n++) {
        let rect = u_rune.params[2 + 2 * n];
        let r = u_rune.params[3 + 2 * n].x;
        let half = rect.zw * 0.5;
        let q = p - rect.xy - half;
        let d = edge(q, half, r);
        if (d > 0.5) { continue; }
        let e = 0.5;
        let g = vec2<f32>(edge(q + vec2<f32>(e, 0.0), half, r) - edge(q - vec2<f32>(e, 0.0), half, r), edge(q + vec2<f32>(0.0, e), half, r) - edge(q - vec2<f32>(0.0, e), half, r));
        let normal = g / max(length(g), 1e-4);
        let u = clamp(1.0 + d / shape.y, 0.0, 1.0);
        let bend = shape.z * u * u * u;
        // Clear at the bent rim, softer towards the middle where words stand on it.
        let by = look.x * (1.0 - 0.75 * u);
        let red = soft(p - normal * bend * (1.0 - shape.w), by);
        let green = soft(p - normal * bend, by);
        let blue = soft(p - normal * bend * (1.0 + shape.w), by);
        var c = vec4<f32>(red.r, green.g, blue.b, max(green.a, max(red.a, blue.a)));
        let light = vec2<f32>(-0.45, -0.89);
        let toward = max(dot(normal, light), 0.0);
        let away = max(-dot(normal, light), 0.0);
        let near = -d;
        let line = exp(-pow((near - 1.3) / 0.7, 2.0)) * (0.75 * pow(toward, 2.0) + 0.35 * pow(away, 3.0));
        let glow = exp(-pow((near - 3.0) / 3.5, 2.0)) * (0.16 * pow(toward, 2.0) + 0.10 * pow(away, 3.0));
        let lit = clamp((line + glow) * look.y, 0.0, 1.0);
        c = c * (1.0 - lit) + vec4<f32>(lit);
        out = mix(out, c, clamp(0.5 - d * u_rune.scale, 0.0, 1.0));
    }
    return out;
}
