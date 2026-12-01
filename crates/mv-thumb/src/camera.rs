use glam::{Mat4, Vec2, Vec3};
use mv_core::Scene;

/// A perspective camera for a square image.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub view: Mat4,
    pub proj: Mat4,
    pub eye: Vec3,
    /// Camera basis in world space.
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

/// Vertical (and horizontal) field of view. Narrow, so thumbnails show little
/// perspective distortion while still reading as 3D.
const FOV_Y: f32 = 25.0 * std::f32::consts::PI / 180.0;

/// The camera basis plus the points being framed.
struct Frame<'a> {
    points: &'a [Vec3],
    right: Vec3,
    up: Vec3,
    back: Vec3,
}

impl Camera {
    /// Places the camera at the given angles and moves it so every vertex of
    /// the scene fits in the image with `margin` left around the model.
    pub fn fit(scene: &Scene, yaw: f32, pitch: f32, margin: f32) -> Camera {
        // Direction from the target to the eye.
        let back = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        );
        let forward = -back;
        let world_up = if forward.cross(Vec3::Y).length_squared() < 1e-6 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward);

        let mut points: Vec<Vec3> = scene
            .draws()
            .flat_map(|(p, m)| p.positions.iter().map(move |&v| m.transform_point3(v)))
            .collect();
        // Splats inside the scene's bounds (which leave out stray ones far
        // away), a sample of them.
        if let Some(splats) = &scene.splats {
            let step = splats.len().div_ceil(50_000).max(1);
            let b = scene.bounds;
            points.extend(
                splats
                    .positions
                    .iter()
                    .step_by(step)
                    .filter(|p| p.cmpge(b.min).all() && p.cmple(b.max).all()),
            );
        }
        let frame = Frame {
            points: &points,
            right,
            up,
            back,
        };

        // Half-extent of the usable image at unit distance.
        let t = (FOV_Y * 0.5).tan() * (1.0 - margin.clamp(0.0, 0.45) * 2.0);
        let mut center = scene.bounds.center();

        // Fit around the box centre, then recentre on the projected silhouette
        // (a perspective view of an off-centre shape is not centred) and refit.
        for _ in 0..2 {
            let dist = frame.fit_distance(center, t);
            let (min, max) = frame.projected_extent(center, dist);
            let mid = (min + max) * 0.5;
            // `mid` is a slope; at the target's depth it is `mid * dist` units.
            center += (right * mid.x + up * mid.y) * dist;
        }
        let dist = frame.fit_distance(center, t);

        let eye = center + back * dist;
        let radius = scene.bounds.radius().max(1e-6);
        let near = (dist - radius * 2.0).max(dist * 1e-3);
        let far = dist + radius * 2.0;
        Camera {
            view: glam::camera::rh::view::look_at_mat4(eye, center, up),
            proj: glam::camera::rh::proj::directx::perspective(FOV_Y, 1.0, near, far),
            eye,
            right,
            up,
            forward,
        }
    }

    pub fn view_proj(&self) -> Mat4 {
        self.proj * self.view
    }
}

impl Frame<'_> {
    /// Smallest eye distance (along `back` from `center`) at which every point
    /// is inside a frustum whose half-extent at unit distance is `t`.
    fn fit_distance(&self, center: Vec3, t: f32) -> f32 {
        let mut dist: f32 = 1e-6;
        for &p in self.points {
            let d = p - center;
            let x = d.dot(self.right).abs();
            let y = d.dot(self.up).abs();
            let z = d.dot(self.back);
            dist = dist.max(z + x.max(y) / t);
        }
        dist
    }

    /// Extent of the points on the image plane, as slopes (x / depth,
    /// y / depth) seen from an eye `dist` behind `center`.
    fn projected_extent(&self, center: Vec3, dist: f32) -> (Vec2, Vec2) {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for &p in self.points {
            let d = p - center;
            let depth = (dist - d.dot(self.back)).max(1e-6);
            let s = Vec2::new(d.dot(self.right), d.dot(self.up)) / depth;
            min = min.min(s);
            max = max.max(s);
        }
        (min, max)
    }
}
