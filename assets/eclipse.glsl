// mzb — Eclipse. One horizon across the canvas.
precision highp float;
varying vec2 v_coords;
uniform sampler2D tex;
uniform vec2 u_camera;
uniform vec2 u_output_size;
uniform vec2 u_texture_size;
uniform float u_zoom;

void main() {
    float z = clamp(u_zoom, 0.001, 1.0);
    float overview = 1.0 - smoothstep(0.12, 0.9, z);
    vec2 center = u_camera + 0.5 * u_output_size;
    vec2 viewport = u_output_size * z;
    float aspect = (viewport.x * u_texture_size.y) / (viewport.y * u_texture_size.x);
    vec2 fill = min(vec2(aspect, 1.0 / aspect), vec2(1.0));

    // The margins absorb camera travel. Keep the texture upright at any zoom.
    float span = mix(0.930, 0.999, overview);
    vec2 roam = center / max(viewport, vec2(1.0));
    vec2 drift = 0.44 * (1.0 - span) * sin(roam * vec2(1.51, 1.32));
    vec2 uv = 0.5 + fill * (span * (v_coords - 0.5) + drift);
    vec3 rgb = texture2D(tex, uv).rgb;
    float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    vec3 farColor = mix(rgb, vec3(luma), 0.32) * (0.43 / (1.0 + 0.45 * luma));
    gl_FragColor = vec4(mix(rgb, farColor, overview), 1.0);
}
