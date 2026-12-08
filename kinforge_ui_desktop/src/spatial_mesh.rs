//! Native 3D geometry for the family workspace.
use super::*;
use eframe::glow::{self, HasContext};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

type V = [f32; 3];
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V, s: f32) -> V {
    a.map(|x| x * s)
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn length(a: V) -> f32 {
    a.iter().map(|x| x * x).sum::<f32>().sqrt()
}
fn unit(a: V) -> V {
    mul(a, 1. / length(a).max(0.000001))
}
/// Camera-facing solid portrait plaque. The same convex planes are used for
/// GPU geometry and hit testing; dimensions are in camera-space units.
#[derive(Clone, Copy)]
pub(super) struct IdentityCard {
    center: V,
    dimensions: (f32, f32, f32, f32),
}
impl IdentityCard {
    pub(super) fn portrait(center: V, radius: f32) -> Self {
        Self {
            center,
            dimensions: (radius * 1.05, radius * 0.90, radius * 0.20, radius * 0.23),
        }
    }
    /// A nameplate's front is at its projected anchor; the body extrudes away.
    pub(super) fn nameplate(
        front: V,
        half_width: f32,
        half_height: f32,
        half_depth: f32,
        chamfer: f32,
    ) -> Self {
        Self {
            center: sub(front, [0., 0., half_depth]),
            dimensions: (
                half_width,
                half_height,
                half_depth,
                chamfer.min(half_width).min(half_height),
            ),
        }
    }
    fn dimensions(self) -> (f32, f32, f32, f32) {
        self.dimensions
    }
    pub(super) fn front(self) -> V {
        add(self.center, [0., 0., self.dimensions().2])
    }
    fn outline(self) -> [[f32; 2]; 8] {
        let (x, y, _, c) = self.dimensions();
        [
            [x - c, y],
            [-x + c, y],
            [-x, y - c],
            [-x, -y + c],
            [-x + c, -y],
            [x - c, -y],
            [x, -y + c],
            [x, y - c],
        ]
    }
    pub(super) fn corners(self) -> impl Iterator<Item = V> {
        let z = self.dimensions().2;
        self.outline()
            .into_iter()
            .flat_map(move |p| [-z, z].map(|z| add(self.center, [p[0], p[1], z])))
    }
    /// Ray is parameterized in camera depth, with origin at the camera.
    pub(super) fn intersect(self, origin: V, direction: V, near: f32, far: f32) -> Option<f32> {
        let (x, y, z, c) = self.dimensions();
        if [x, y, z, c].iter().any(|v| !v.is_finite() || *v <= 0.) {
            return None;
        }
        let o = sub(origin, self.center);

        let planes = [
            ([1., 0., 0.], x),
            ([-1., 0., 0.], x),
            ([0., 1., 0.], y),
            ([0., -1., 0.], y),
            ([0., 0., 1.], z),
            ([0., 0., -1.], z),
            ([1., 1., 0.], x + y - c),
            ([-1., 1., 0.], x + y - c),
            ([1., -1., 0.], x + y - c),
            ([-1., -1., 0.], x + y - c),
        ];
        let dot = |a: V, b: V| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let (mut entry, mut exit) = (near, far);
        for (n, limit) in planes {
            let remain = limit - dot(n, o);
            let slope = dot(n, direction);
            if slope.abs() < 1e-7 {
                if remain < 0. {
                    return None;
                }
            } else if slope < 0. {
                entry = entry.max(remain / slope);
            } else {
                exit = exit.min(remain / slope);
            }
            if entry > exit {
                return None;
            }
        }
        entry.is_finite().then_some(entry)
    }
}

#[derive(Default)]
pub(super) struct Mesh {
    vertices: Vec<f32>,
}
impl Mesh {
    fn vertex(&mut self, p: V, n: V, c: V) {
        self.vertices.extend(p);
        self.vertices.extend(n);
        self.vertices.extend(c);
    }
    pub(super) fn sphere(&mut self, center: V, r: f32, color: V, detail: usize) {
        let n = detail.clamp(6, 96);
        let rows = n / 2;
        let sample = |row: usize, col: usize| {
            let phi = std::f32::consts::PI * row as f32 / rows as f32;
            let theta = std::f32::consts::TAU * col as f32 / n as f32;
            [phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()]
        };
        for i in 0..rows {
            for j in 0..n {
                let a = sample(i, j);
                let b = sample(i + 1, j);
                let c = sample(i + 1, j + 1);
                let d = sample(i, j + 1);
                for v in [a, b, c, a, c, d] {
                    self.vertex(add(center, mul(v, r)), v, color);
                }
            }
        }
    }
    pub(super) fn identity_card(&mut self, card: IdentityCard, accent: V) {
        self.plaque(card, [0.10, 0.17, 0.23], accent);
    }
    pub(super) fn plaque(&mut self, card: IdentityCard, face: V, accent: V) {
        let outline = card.outline();
        let z = card.dimensions().2;
        let front = card.front();
        let back = add(card.center, [0., 0., -z]);

        for i in 0..8 {
            let a = outline[i];
            let b = outline[(i + 1) % 8];
            let af = add(front, [a[0], a[1], 0.]);
            let bf = add(front, [b[0], b[1], 0.]);
            let ab = add(back, [a[0], a[1], 0.]);
            let bb = add(back, [b[0], b[1], 0.]);
            for p in [front, af, bf] {
                self.vertex(p, [0., 0., 1.], face);
            }
            for p in [back, bb, ab] {
                self.vertex(p, [0., 0., -1.], accent);
            }
            let n = unit([b[1] - a[1], a[0] - b[0], 0.]);
            for p in [af, ab, bb, af, bb, bf] {
                self.vertex(p, n, accent);
            }
        }
    }

    pub(super) fn link(&mut self, a: V, b: V, r: f32, color: V) {
        let d = sub(b, a);
        if length(d) < 0.00001 {
            return;
        }
        let axis = unit(d);
        let u = unit(cross(
            axis,
            if axis[1].abs() > 0.9 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        ));
        let v = cross(axis, u);
        let ring = |i: usize| {
            let t = std::f32::consts::TAU * i as f32 / 8.;
            add(mul(u, t.cos()), mul(v, t.sin()))
        };
        for i in 0..8 {
            let n = ring(i);
            let m = ring(i + 1);
            for (p, normal) in [(a, n), (b, n), (b, m), (a, n), (b, m), (a, m)] {
                self.vertex(add(p, mul(normal, r)), normal, color);
            }
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Camera {
    pub scale: f32,
    pub distance: f32,
    pub pan: egui::Vec2,
    pub size: egui::Vec2,
}
impl Camera {
    fn uniforms(self) -> [f32; 4] {
        [
            2. * self.scale / self.size.x,
            2. * self.scale / self.size.y,
            2. * self.pan.x / self.size.x,
            -2. * self.pan.y / self.size.y,
        ]
    }
}
const VERTEX: &str = r#"#version 330 core
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec3 color;
uniform vec4 camera;
uniform float distance;
out vec3 N;
out vec3 C;
void main() {
    float w=distance-position.z;
    float near=distance*0.15;
    float far=distance*2.5;
    gl_Position=vec4(position.x*camera.x*distance+camera.z*w,
                     position.y*camera.y*distance+camera.w*w,
                     (far+near)/(far-near)*w-2.0*far*near/(far-near),w);
    N=normal; C=color;
}"#;
const FRAGMENT: &str = r#"#version 330 core
in vec3 N;
in vec3 C;
uniform vec3 earth;
uniform sampler2D earth_map;
out vec4 outputColor;
void main(){
    vec3 n=normalize(N);
    vec3 l=normalize(vec3(-0.45,0.7,0.9));
    float diffuse=max(dot(n,l),0.0);
    float spec=pow(max(dot(n,normalize(l+vec3(0.0,0.0,1.0))),0.0),32.0);
    float rim=pow(1.0-max(n.z,0.0),3.0);
    if (earth.x>0.5) {
        float st=sin(earth.y), ct=cos(earth.y);
        float lat=asin(clamp(n.y*ct+n.z*st,-1.0,1.0));
        float lon=atan(n.x,n.z*ct-n.y*st)+earth.z;
        vec2 uv=vec2(lon/6.28318530718+0.5,0.5-lat/3.14159265359);
        vec3 albedo=texture(earth_map,uv).rgb;
        vec3 lit=albedo*(0.68+0.32*diffuse);
        outputColor=vec4(lit+vec3(0.04,0.10,0.16)*rim+vec3(0.018*spec),1.0);
    } else {
        outputColor=vec4(C*(0.30+0.68*diffuse)+vec3(0.25*spec+0.08*rim),1.0);
    }
}"#;
struct Resources {
    program: glow::Program,
    vao: glow::VertexArray,
    buffer: glow::Buffer,
    earth_texture: Option<glow::Texture>,
}
thread_local! {static RESOURCES:RefCell<Option<Resources>>=const{RefCell::new(None)};}
impl Resources {
    // Called only by the native render thread with its active GL context.
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            let result = (|| -> Result<(), String> {
                for (kind, source) in [
                    (glow::VERTEX_SHADER, VERTEX),
                    (glow::FRAGMENT_SHADER, FRAGMENT),
                ] {
                    let shader = gl.create_shader(kind)?;
                    shaders.push(shader);
                    gl.shader_source(shader, source);
                    gl.compile_shader(shader);
                    if !gl.get_shader_compile_status(shader) {
                        return Err(gl.get_shader_info_log(shader));
                    }
                    gl.attach_shader(program, shader);
                }
                gl.link_program(program);
                if !gl.get_program_link_status(program) {
                    return Err(gl.get_program_info_log(program));
                }
                Ok(())
            })();
            for shader in shaders {
                gl.delete_shader(shader);
            }
            if let Err(e) = result {
                gl.delete_program(program);
                return Err(e);
            }
            let vao = match gl.create_vertex_array() {
                Ok(v) => v,
                Err(e) => {
                    gl.delete_program(program);
                    return Err(e);
                }
            };
            let buffer = match gl.create_buffer() {
                Ok(v) => v,
                Err(e) => {
                    gl.delete_vertex_array(vao);
                    gl.delete_program(program);
                    return Err(e);
                }
            };
            Ok(Self {
                program,
                vao,
                buffer,
                earth_texture: None,
            })
        }
    }
    unsafe fn ensure_earth(&mut self, gl: &glow::Context) -> Result<(), String> {
        if self.earth_texture.is_some() {
            return Ok(());
        }
        let original = image::load_from_memory(include_bytes!("../assets/earth-blue-marble.jpg"))
            .map_err(|e| e.to_string())?
            .to_rgb8();
        let max = unsafe { gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) };
        if max < 1024 {
            return Err("Earth texture exceeds available GPU capability".into());
        }
        let image = if original.width() > max as u32 {
            image::imageops::resize(
                &original,
                max as u32,
                max as u32 / 2,
                image::imageops::FilterType::Triangle,
            )
        } else {
            original
        };
        unsafe {
            let texture = gl.create_texture()?;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGB8 as i32,
                image.width() as i32,
                image.height() as i32,
                0,
                glow::RGB,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(image.as_raw())),
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR_MIPMAP_LINEAR as i32,
            );
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                gl.delete_texture(texture);
                return Err(format!("Earth texture upload: GL error {error}"));
            }
            self.earth_texture = Some(texture);
        }
        Ok(())
    }
    unsafe fn destroy(self, gl: &glow::Context) {
        unsafe {
            if let Some(texture) = self.earth_texture {
                gl.delete_texture(texture);
            }
            gl.delete_buffer(self.buffer);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}
pub(crate) fn release(gl: &glow::Context) {
    RESOURCES.with(|slot| {
        if let Some(r) = slot.borrow_mut().take() {
            unsafe {
                r.destroy(gl);
            }
        }
    });
}
pub(super) fn native_available(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("kinforge-native-gl")))
        .unwrap_or(false)
}
pub(super) fn callback(
    mesh: Mesh,
    camera: Camera,
    area: egui::Rect,
    status: Arc<AtomicU8>,
    ctx: egui::Context,
) -> egui::PaintCallback {
    callback_surface(mesh, camera, area, status, ctx, None)
}

#[allow(dead_code)] // Also included by the family-only QA examples.
pub(super) fn globe_callback(
    mesh: Mesh,
    camera: Camera,
    area: egui::Rect,
    status: Arc<AtomicU8>,
    ctx: egui::Context,
    orientation: [f32; 2],
) -> egui::PaintCallback {
    callback_surface(mesh, camera, area, status, ctx, Some(orientation))
}

fn callback_surface(
    mesh: Mesh,
    camera: Camera,
    area: egui::Rect,
    status: Arc<AtomicU8>,
    ctx: egui::Context,
    earth: Option<[f32; 2]>,
) -> egui::PaintCallback {
    egui::PaintCallback {
        rect: area,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let result = RESOURCES.with(|slot| -> Result<(), String> {
                let mut cache = slot.borrow_mut();
                unsafe {
                    if cache.is_none() {
                        *cache = Some(Resources::new(gl)?);
                    }
                    let resources = cache.as_mut().expect("initialized");
                    if earth.is_some() {
                        resources.ensure_earth(gl)?;
                    }
                    let viewport = info.viewport_in_pixels();
                    if viewport.width_px <= 0 || viewport.height_px <= 0 {
                        return Ok(());
                    }
                    let mut scissor = [0; 4];
                    gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
                    let x = scissor[0].max(viewport.left_px);
                    let y = scissor[1].max(viewport.from_bottom_px);
                    let right = (scissor[0] + scissor[2]).min(viewport.left_px + viewport.width_px);
                    let top =
                        (scissor[1] + scissor[3]).min(viewport.from_bottom_px + viewport.height_px);
                    gl.scissor(x, y, (right - x).max(0), (top - y).max(0));
                    gl.enable(glow::DEPTH_TEST);
                    gl.depth_func(glow::LEQUAL);
                    gl.depth_mask(true);
                    gl.clear_depth_f32(1.0);
                    gl.clear(glow::DEPTH_BUFFER_BIT);
                    gl.disable(glow::BLEND);
                    gl.disable(glow::CULL_FACE);
                    gl.use_program(Some(resources.program));
                    gl.bind_vertex_array(Some(resources.vao));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(resources.buffer));
                    // f32 slice has contiguous initialized bytes; borrowed only for the upload.
                    let bytes = std::slice::from_raw_parts(
                        mesh.vertices.as_ptr().cast::<u8>(),
                        std::mem::size_of_val(mesh.vertices.as_slice()),
                    );
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
                    for i in 0..3 {
                        gl.enable_vertex_attrib_array(i);
                        gl.vertex_attrib_pointer_f32(i, 3, glow::FLOAT, false, 36, i as i32 * 12);
                    }
                    let values = camera.uniforms();
                    gl.uniform_4_f32_slice(
                        gl.get_uniform_location(resources.program, "camera")
                            .as_ref(),
                        &values,
                    );
                    gl.uniform_1_f32(
                        gl.get_uniform_location(resources.program, "distance")
                            .as_ref(),
                        camera.distance,
                    );
                    let surface = earth.map_or([0., 0., 0.], |[lat, lon]| {
                        [1., lat.to_radians(), lon.to_radians()]
                    });
                    gl.uniform_3_f32_slice(
                        gl.get_uniform_location(resources.program, "earth").as_ref(),
                        &surface,
                    );
                    gl.uniform_1_i32(
                        gl.get_uniform_location(resources.program, "earth_map")
                            .as_ref(),
                        0,
                    );
                    if earth.is_some() {
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, resources.earth_texture);
                    }
                    gl.draw_arrays(glow::TRIANGLES, 0, (mesh.vertices.len() / 9) as i32);
                    if earth.is_some() {
                        gl.bind_texture(glow::TEXTURE_2D, None);
                    }
                    gl.bind_vertex_array(None);
                    gl.bind_buffer(glow::ARRAY_BUFFER, None);
                    gl.use_program(None);
                    gl.disable(glow::DEPTH_TEST);
                    gl.depth_mask(false);
                    gl.scissor(scissor[0], scissor[1], scissor[2], scissor[3]);
                    let error = gl.get_error();
                    if error != glow::NO_ERROR {
                        return Err(format!("GL error {error}"));
                    }
                    Ok(())
                }
            });
            let next = if result.is_ok() { 1 } else { 2 };
            if status.swap(next, Ordering::AcqRel) != next {
                ctx.request_repaint();
            }
        })),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solid_identity_card_geometry_and_pick_agree() {
        let card = IdentityCard::portrait([0., 0., 1.], 1.);
        let mut mesh = Mesh::default();
        mesh.identity_card(card, [0.2, 0.6, 0.8]);
        assert_eq!(mesh.vertices.len() / 9, 96);
        assert_eq!(card.corners().count(), 16);
        for v in mesh.vertices.as_chunks::<9>().0 {
            assert!(v.iter().all(|v| v.is_finite()));
            assert!((length([v[3], v[4], v[5]]) - 1.).abs() < 1e-5);
        }
        assert!(
            (card
                .intersect([0., 0., 8.], [0., 0., -1.], 1., 20.)
                .unwrap()
                - 6.8)
                .abs()
                < 1e-5
        );
        assert!(card
            .intersect([1.04, 0.89, 8.], [0., 0., -1.], 1., 20.)
            .is_none());
        assert!(card
            .intersect([0.8, 0., 8.], [0., 0., -1.], 1., 20.)
            .is_some());
        assert!(card
            .intersect([2., 0., 8.], [0., 0., -1.], 1., 20.)
            .is_none());
    }

    #[test]
    fn nameplate_has_independent_dimensions_and_exact_pick() {
        let plate = IdentityCard::nameplate([0., 0., 2.], 1.8, 0.45, 0.06, 0.08);
        assert_eq!(plate.front(), [0., 0., 2.]);
        assert!(
            (plate
                .intersect([1.7, 0., 8.], [0., 0., -1.], 1., 20.)
                .unwrap()
                - 6.)
                .abs()
                < 1e-5
        );
        assert!(plate
            .intersect([1.79, 0.44, 8.], [0., 0., -1.], 1., 20.)
            .is_none());
        assert!(plate
            .intersect([0., 0.6, 8.], [0., 0., -1.], 1., 20.)
            .is_none());
    }

    #[test]
    fn solid_geometry_has_finite_unit_normals_and_bounded_size() {
        let mut mesh = Mesh::default();
        mesh.sphere([0., 0., 0.], 1., [0.2, 0.6, 0.8], 16);
        mesh.link([0., 0., 0.], [0., 2., 0.], 0.1, [1., 0., 0.]);
        assert_eq!(mesh.vertices.len() / 9, 16 * 8 * 6 + 8 * 6);
        assert!(mesh.vertices.iter().all(|v| v.is_finite()));
        for v in mesh.vertices.as_chunks::<9>().0 {
            assert!((length([v[3], v[4], v[5]]) - 1.).abs() < 0.00001);
        }
        let before = mesh.vertices.len();
        mesh.link([1.; 3], [1.; 3], 0.1, [1.; 3]);
        assert_eq!(mesh.vertices.len(), before);
    }
}
