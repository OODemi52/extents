// D65 Oklab opponent coordinates, from Björn Ottosson's published transform.
// https://bottosson.github.io/posts/oklab/
fn oklab_from_roots(roots: vec3<f32>) -> vec3<f32> {
  return vec3<f32>(
    dot(roots, vec3<f32>(0.2104542553, 0.7936177850, -0.0040720468)),
    dot(roots, vec3<f32>(1.9779984951, -2.4285922050, 0.4505937099)),
    dot(roots, vec3<f32>(0.0259040371, 0.7827717662, -0.8086757660))
  );
}

fn oklab_chroma_roots(ab: vec2<f32>) -> vec3<f32> {
  return vec3<f32>(
    dot(ab, vec2<f32>(0.3963377774, 0.2158037573)),
    dot(ab, vec2<f32>(-0.1055613458, -0.0638541728)),
    dot(ab, vec2<f32>(-0.0894841775, -1.2914855480))
  );
}

fn oklab_to_lms(lightness: f32, ab: vec2<f32>) -> vec3<f32> {
  let roots = vec3<f32>(lightness) + oklab_chroma_roots(ab);
  return roots * roots * roots;
}
