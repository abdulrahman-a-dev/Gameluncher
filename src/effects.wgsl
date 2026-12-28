struct Effect {
  size: vec2f, cover: vec2f,
  race: f32, sparks: f32, orbit: f32, orbit_light: f32,
  glow: vec4f,
  sheen: f32, soft: f32, alpha: f32, mode: f32,
}
@group(0) @binding(0) var<uniform> e: Effect;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

struct Out { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return Out(vec4f(p * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), p);
}

fn round_box(q: vec2f, half: vec2f, r: f32) -> f32 {
  let d = abs(q) - half + r;
  return length(max(d, vec2f(0.))) + min(max(d.x, d.y), 0.) - r;
}
fn over(top: vec4f, under: vec4f) -> vec4f { return top + under * (1. - top.a); }
fn stops(x: f32, x0: f32, a0: f32, x1: f32, a1: f32) -> f32 { return mix(a0, a1, clamp((x - x0) / (x1 - x0), 0., 1.)); }

// Slint wants colors that are not multiplied by their alpha
@fragment fn fs(in: Out) -> @location(0) vec4f { let c = paint(in); return vec4f(c.rgb / max(c.a, 0.0001), c.a); }
fn paint(in: Out) -> vec4f {
  if (e.mode > 0.5) {
    // the cover with softened sides
    let x = min(in.uv.x, 1. - in.uv.x);
    let m = select(1., clamp(x / max(e.soft, 0.0001), 0., 1.), e.soft > 0.);
    return textureSample(picture, smp, in.uv) * m * e.alpha;
  }
  let q = (in.uv - 0.5) * e.size;
  let px = fwidth(q.x);
  let half = e.cover / 2.;

  // angle, clockwise from the bottom; b = the same on both sides
  let top = degrees(atan2(q.x, -q.y));
  let a = (top + 180.) % 360.;
  let b = min(a, 360. - a);

  let d = round_box(q, half + 7., 18.);
  let ring = clamp(0.5 - d / px, 0., 1.) * clamp(0.5 + (d + 3.) / px, 0., 1.);

  let lit = clamp((e.race - b) * 2. + 0.5, 0., 1.);
  let spark = e.sparks * select(clamp(1. - (b - e.race), 0., 1.), clamp(1. - (e.race - b) / 46., 0., 1.), b <= e.race);
  let o = ((top - e.orbit) % 360. + 360.) % 360.;
  var orbit = 0.;
  if (o > 345.) { orbit = stops(o, 345., 1., 352., 0.); }
  else if (o > 338.) { orbit = stops(o, 338., .8, 345., 1.); }
  else { orbit = stops(o, 292., 0., 338., .8); }
  orbit *= e.orbit_light;

  let colors = textureSample(picture, smp, (q + half + 17.) / (2. * (half + 17.))).rgb;
  var line = vec4f(colors, 1.) * lit;
  line = over(vec4f(spark), line);
  line = over(vec4f(orbit), line);

  // soft light around the line: a blurred 3 px line, twice, like the mockup's two shadows
  let near = max(smoothstep(e.race + 6., e.race - 6., b), max(spark, orbit));
  let c = d + 1.5;
  let g1 = 0.239 * .9 * exp(-c * c / 50.) * near;
  let g2 = 0.142 * .6 * exp(-c * c / 512.) * near;
  let glow = over(vec4f(mix(e.glow.rgb, vec3f(1.), .2), 1.) * g1, vec4f(e.glow.rgb, 1.) * g2);
  var c4 = over(line * ring, glow);

  // the sheet of light crossing the cover once
  if (e.sheen > -0.7 && e.sheen < 0.7) {
    let box = e.cover * vec2f(2.2, 1.4);
    let dir = vec2f(0.92718, 0.37461);
    let t = 0.5 + dot(q - vec2f(e.sheen * box.x, 0.), dir) / dot(box, dir);
    var s = 0.;
    if (t > .515) { s = stops(t, .515, .2, .6, 0.); }
    else if (t > .5) { s = stops(t, .5, .733, .515, .2); }
    else if (t > .49) { s = stops(t, .49, .333, .5, .733); }
    else { s = stops(t, .42, 0., .49, .333); }
    c4 = over(vec4f(s * clamp(0.5 - round_box(q, half, 12.) / px, 0., 1.)), c4);
  }
  return c4;
}
