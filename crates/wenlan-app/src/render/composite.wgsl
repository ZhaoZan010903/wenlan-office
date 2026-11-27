@group(0) @binding(0) var tile: texture_2d<f32>;
@group(0) @binding(1) var tile_sampler: sampler;
struct Vertex { @builtin(position) pos:vec4f, @location(0) uv:vec2f }
@vertex fn vertex(@builtin(vertex_index) i:u32)->Vertex{
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Vertex(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment fn unorm_target(v:Vertex)->@location(0) vec4f{
    return textureSample(tile,tile_sampler,v.uv);
}
@fragment fn srgb_target(v:Vertex)->@location(0) vec4f{
    let c = textureSample(tile,tile_sampler,v.uv);
    let srgb = clamp(c.rgb / max(c.a, 0.00001),vec3f(0.0),vec3f(1.0));
    let linear = select(pow((srgb+0.055)/1.055,vec3f(2.4)),srgb/12.92,srgb<=vec3f(0.04045));
    return vec4f(linear*c.a,c.a);
}
