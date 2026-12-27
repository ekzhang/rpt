use rand::{rngs::StdRng, Rng};

use super::{HitRecord, Ray, Shape};
use crate::kdtree::{Bounded, BoundingBox, KdTree};

/// A triangle with three vertices and three normals
#[derive(Copy, Clone)]
pub struct Triangle {
    /// The first vertex
    pub v1: glm::DVec3,
    /// The second vertex
    pub v2: glm::DVec3,
    /// The third vertex
    pub v3: glm::DVec3,

    /// The first normal vector
    pub n1: glm::DVec3,
    /// The second normal vector
    pub n2: glm::DVec3,
    /// The third normal vector
    pub n3: glm::DVec3,
}

impl Triangle {
    /// Construct a triangle from three vertices, inferring the normals
    pub fn from_vertices(v1: glm::DVec3, v2: glm::DVec3, v3: glm::DVec3) -> Self {
        let n = (v2 - v1).cross(&(v3 - v1)).normalize();
        Self {
            v1,
            v2,
            v3,
            n1: n,
            n2: n,
            n3: n,
        }
    }
}

impl Bounded for Triangle {
    fn bounding_box(&self) -> BoundingBox {
        BoundingBox {
            p_min: glm::min3(&self.v1, &self.v2, &self.v3),
            p_max: glm::max3(&self.v1, &self.v2, &self.v3),
        }
    }
}

impl Shape for Triangle {
    fn intersect(&self, ray: &Ray, t_min: f64, record: &mut HitRecord) -> bool {
        // Möller-Trumbore ray-triangle intersection (double-sided, deferred division)
        let e1 = self.v2 - self.v1;
        let e2 = self.v3 - self.v1;
        let pvec = ray.dir.cross(&e2);
        let det = e1.dot(&pvec);
        let abs_det = det.abs();
        if !(abs_det >= f64::MIN_POSITIVE && abs_det.is_finite()) {
            // Parallel ray and plane of triangle (or degenerate triangle)
            return false;
        }
        let sign = 1.0_f64.copysign(det);
        let tvec = ray.origin - self.v1;
        let v_num = tvec.dot(&pvec) * sign;
        if !(v_num >= 0.0 && v_num <= abs_det) {
            return false;
        }
        let qvec = tvec.cross(&e1);
        let w_num = ray.dir.dot(&qvec) * sign;
        if !(w_num >= 0.0 && v_num + w_num <= abs_det) {
            return false;
        }
        let t_num = e2.dot(&qvec) * sign;
        if !(t_num >= t_min * abs_det && t_num < record.time * abs_det) {
            return false;
        }
        // Match the original |plane_normal . ray.dir| >= 1e-8 grazing-ray cutoff without sqrt
        let n_sq = e1.cross(&e2).norm_squared();
        if !(n_sq > 0.0 && det * det >= 1e-16 * n_sq) {
            return false;
        }
        let inv_det = abs_det.recip();
        let time = t_num * inv_det;
        if !(time >= t_min && time < record.time) {
            return false;
        }
        let v = v_num * inv_det;
        let w = w_num * inv_det;
        let u = (abs_det - (v_num + w_num)) * inv_det;
        record.time = time;
        record.normal = (u * self.n1 + v * self.n2 + w * self.n3).normalize();
        true
    }

    fn sample(&self, _target: &glm::DVec3, rng: &mut StdRng) -> (glm::DVec3, glm::DVec3, f64) {
        let mut u: f64 = rng.gen();
        let mut v: f64 = rng.gen();
        while u + v > 1.0 {
            u = rng.gen();
            v = rng.gen();
        }
        let w = 1.0 - u - v;
        let area: f64 = 0.5 * (self.v2 - self.v1).cross(&(self.v3 - self.v1)).magnitude();
        (
            u * self.v1 + v * self.v2 + w * self.v3,
            (u * self.n1 + v * self.n2 + w * self.n3).normalize(),
            area.recip(),
        )
    }
}

/// A triangle mesh, stored using a kd-tree
pub type Mesh = KdTree<Triangle>;

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn reference_triangle_intersect(
        tri: &Triangle,
        ray: &Ray,
        t_min: f64,
        record: &mut HitRecord,
    ) -> bool {
        let (d0, d1) = (tri.v2 - tri.v1, tri.v3 - tri.v1);
        let plane_normal = d0.cross(&d1).normalize();
        let cosine = plane_normal.dot(&ray.dir);
        if cosine.abs() < 1e-8 {
            return false;
        }
        let time = plane_normal.dot(&(tri.v1 - ray.origin)) / cosine;
        if time < t_min || time >= record.time {
            return false;
        }

        let d2 = ray.at(time) - tri.v1;
        let d00 = d0.dot(&d0);
        let d01 = d0.dot(&d1);
        let d11 = d1.dot(&d1);
        let d20 = d2.dot(&d0);
        let d21 = d2.dot(&d1);
        let denom = d00 * d11 - d01 * d01;
        let v = (d11 * d20 - d01 * d21) / denom;
        let w = (d00 * d21 - d01 * d20) / denom;
        let u = 1.0 - v - w;

        if u >= 0.0 && v >= 0.0 && w >= 0.0 {
            record.time = time;
            record.normal = (u * tri.n1 + v * tri.n2 + w * tri.n3).normalize();
            true
        } else {
            false
        }
    }

    fn rand_vec3(rng: &mut StdRng, scale: f64) -> glm::DVec3 {
        glm::vec3(
            rng.gen_range(-scale..scale),
            rng.gen_range(-scale..scale),
            rng.gen_range(-scale..scale),
        )
    }

    #[test]
    fn triangle_intersect_edge_and_degenerate_cases() {
        let tri = Triangle {
            v1: glm::vec3(0.0, 0.0, 0.0),
            v2: glm::vec3(1.0, 0.0, 0.0),
            v3: glm::vec3(0.0, 1.0, 0.0),
            n1: glm::vec3(0.0, 0.0, 1.0),
            n2: glm::vec3(1.0, 0.0, 1.0).normalize(),
            n3: glm::vec3(0.0, 1.0, 1.0).normalize(),
        };

        // Front-face interior hit with smooth normal interpolation
        let ray_front = Ray {
            origin: glm::vec3(0.25, 0.25, 2.0),
            dir: glm::vec3(0.0, 0.0, -1.0),
        };
        let mut rec_opt = HitRecord::new();
        let mut rec_ref = HitRecord::new();
        assert!(tri.intersect(&ray_front, 1e-12, &mut rec_opt));
        assert!(reference_triangle_intersect(
            &tri,
            &ray_front,
            1e-12,
            &mut rec_ref
        ));
        assert!((rec_opt.time - 2.0).abs() < 1e-14);
        assert!((rec_opt.normal - rec_ref.normal).magnitude() < 1e-14);

        // Back-face hit (double-sided)
        let ray_back = Ray {
            origin: glm::vec3(0.25, 0.25, -3.0),
            dir: glm::vec3(0.0, 0.0, 1.0),
        };
        let mut rec_opt = HitRecord::new();
        let mut rec_ref = HitRecord::new();
        assert!(tri.intersect(&ray_back, 1e-12, &mut rec_opt));
        assert!(reference_triangle_intersect(
            &tri,
            &ray_back,
            1e-12,
            &mut rec_ref
        ));
        assert!((rec_opt.time - 3.0).abs() < 1e-14);
        assert!((rec_opt.normal - rec_ref.normal).magnitude() < 1e-14);

        // Exact vertices and edge midpoints
        for &(x, y) in &[
            (0.0, 0.0),
            (1.0, 0.0),
            (0.0, 1.0),
            (0.5, 0.0),
            (0.0, 0.5),
            (0.5, 0.5),
        ] {
            let ray = Ray {
                origin: glm::vec3(x, y, 1.5),
                dir: glm::vec3(0.0, 0.0, -1.0),
            };
            let mut rec = HitRecord::new();
            assert!(
                tri.intersect(&ray, 1e-12, &mut rec),
                "vertex/edge ({}, {})",
                x,
                y
            );
            assert!((rec.time - 1.5).abs() < 1e-14);
        }

        // Just outside each of the 3 edges
        for &(x, y) in &[(-1e-6, 0.25), (0.25, -1e-6), (0.5 + 1e-6, 0.5 + 1e-6)] {
            let ray = Ray {
                origin: glm::vec3(x, y, 1.5),
                dir: glm::vec3(0.0, 0.0, -1.0),
            };
            let mut rec = HitRecord::new();
            assert!(
                !tri.intersect(&ray, 1e-12, &mut rec),
                "outside ({}, {})",
                x,
                y
            );
            assert!(rec.time.is_infinite());
        }

        // Parallel rays (in-plane and offset)
        for &z in &[0.0, 1.0] {
            let ray = Ray {
                origin: glm::vec3(-1.0, 0.25, z),
                dir: glm::vec3(1.0, 0.0, 0.0),
            };
            let mut rec = HitRecord::new();
            assert!(!tri.intersect(&ray, 1e-12, &mut rec));
        }

        // Grazing ray below 1e-8 cosine cutoff must miss; above cutoff must hit
        let grazing_miss = Ray {
            origin: glm::vec3(0.25, 0.25, 1e-10),
            dir: glm::vec3(1.0, 0.0, -1e-10).normalize(),
        };
        let mut rec = HitRecord::new();
        assert!(!tri.intersect(&grazing_miss, 1e-12, &mut rec));

        let grazing_hit = Ray {
            origin: glm::vec3(-0.25, 0.25, 0.5e-6),
            dir: glm::vec3(1.0, 0.0, -1e-6).normalize(),
        };
        let mut rec_opt = HitRecord::new();
        let mut rec_ref = HitRecord::new();
        assert!(tri.intersect(&grazing_hit, 1e-12, &mut rec_opt));
        assert!(reference_triangle_intersect(
            &tri,
            &grazing_hit,
            1e-12,
            &mut rec_ref
        ));
        assert!((rec_opt.time - rec_ref.time).abs() < 1e-9);

        // Behind-origin hit, t < t_min, and occluded by existing record.time
        let behind = Ray {
            origin: glm::vec3(0.25, 0.25, -2.0),
            dir: glm::vec3(0.0, 0.0, -1.0),
        };
        let mut rec = HitRecord::new();
        assert!(!tri.intersect(&behind, 1e-12, &mut rec));

        let mut rec = HitRecord::new();
        assert!(!tri.intersect(&ray_front, 2.5, &mut rec));
        assert!(rec.time.is_infinite());

        let mut rec = HitRecord {
            time: 1.5,
            normal: glm::vec3(1.0, 0.0, 0.0),
        };
        assert!(!tri.intersect(&ray_front, 1e-12, &mut rec));
        assert_eq!(rec.time, 1.5);
        assert_eq!(rec.normal, glm::vec3(1.0, 0.0, 0.0));

        // Tiny triangle (area ~ 5e-9, similar to fine OBJ meshes)
        let tiny = Triangle::from_vertices(
            glm::vec3(0.0, 0.0, 0.0),
            glm::vec3(1e-4, 0.0, 0.0),
            glm::vec3(0.0, 1e-4, 0.0),
        );
        let ray_tiny = Ray {
            origin: glm::vec3(2.5e-5, 2.5e-5, 1.0),
            dir: glm::vec3(0.0, 0.0, -1.0),
        };
        let mut rec_opt = HitRecord::new();
        let mut rec_ref = HitRecord::new();
        assert!(tiny.intersect(&ray_tiny, 1e-12, &mut rec_opt));
        assert!(reference_triangle_intersect(
            &tiny,
            &ray_tiny,
            1e-12,
            &mut rec_ref
        ));
        assert!((rec_opt.time - rec_ref.time).abs() < 1e-12);

        // Degenerate collinear triangle
        let degen = Triangle {
            v1: glm::vec3(0.0, 0.0, 0.0),
            v2: glm::vec3(1.0, 0.0, 0.0),
            v3: glm::vec3(2.0, 0.0, 0.0),
            n1: glm::vec3(0.0, 0.0, 1.0),
            n2: glm::vec3(0.0, 0.0, 1.0),
            n3: glm::vec3(0.0, 0.0, 1.0),
        };
        let mut rec = HitRecord::new();
        assert!(!degen.intersect(&ray_front, 1e-12, &mut rec));
    }

    #[test]
    fn triangle_intersect_parity_randomized() {
        let mut rng = StdRng::seed_from_u64(0x5EED_7A1A);
        let scales = [1e-4, 1.0, 50.0];
        let mut hits = 0usize;
        let mut misses = 0usize;

        for idx in 0..6000 {
            let scale = scales[idx % scales.len()];
            let v1 = rand_vec3(&mut rng, scale);
            let v2 = v1 + rand_vec3(&mut rng, scale);
            let v3 = v1 + rand_vec3(&mut rng, scale);
            if (v2 - v1).cross(&(v3 - v1)).norm_squared() < (scale * scale * 1e-6).powi(2) {
                continue;
            }
            let n1 = rand_vec3(&mut rng, 1.0).normalize();
            let n2 = rand_vec3(&mut rng, 1.0).normalize();
            let n3 = rand_vec3(&mut rng, 1.0).normalize();
            let tri = Triangle {
                v1,
                v2,
                v3,
                n1,
                n2,
                n3,
            };

            // Half rays aimed near the triangle interior/boundary, half completely random
            let ray = if idx % 2 == 0 {
                let b1: f64 = rng.gen_range(-0.2..1.2);
                let b2: f64 = rng.gen_range(-0.2..1.2);
                let target = v1 + b1 * (v2 - v1) + b2 * (v3 - v1);
                let origin = target + rand_vec3(&mut rng, scale * 3.0);
                let dir_scale = rng.gen_range(0.25..4.0);
                let dir = (target - origin).normalize() * dir_scale;
                Ray { origin, dir }
            } else {
                let origin = rand_vec3(&mut rng, scale * 3.0);
                let dir = rand_vec3(&mut rng, 2.0);
                if dir.norm_squared() < 1e-12 {
                    continue;
                }
                Ray { origin, dir }
            };

            let t_min = if idx % 5 == 0 {
                rng.gen_range(0.0..scale * 2.0)
            } else {
                1e-12
            };
            let initial_t = if idx % 7 == 0 {
                rng.gen_range((scale * 0.1)..(scale * 4.0))
            } else {
                f64::INFINITY
            };

            let mut rec_opt = HitRecord {
                time: initial_t,
                normal: glm::vec3(0.0, 0.0, 0.0),
            };
            let mut rec_ref = HitRecord {
                time: initial_t,
                normal: glm::vec3(0.0, 0.0, 0.0),
            };
            let h_opt = tri.intersect(&ray, t_min, &mut rec_opt);
            let h_ref = reference_triangle_intersect(&tri, &ray, t_min, &mut rec_ref);

            assert_eq!(h_opt, h_ref, "hit/miss mismatch at idx {}", idx);
            if h_opt {
                hits += 1;
                let tol_t = 1e-10 * (1.0 + rec_ref.time.abs());
                assert!(
                    (rec_opt.time - rec_ref.time).abs() <= tol_t,
                    "time mismatch at idx {}: opt={} ref={}",
                    idx,
                    rec_opt.time,
                    rec_ref.time
                );
                assert!(
                    (rec_opt.normal - rec_ref.normal).magnitude() <= 1e-10,
                    "normal mismatch at idx {}: opt={:?} ref={:?}",
                    idx,
                    rec_opt.normal,
                    rec_ref.normal
                );
            } else {
                misses += 1;
                assert_eq!(rec_opt.time, initial_t);
            }
        }
        assert!(hits > 500, "expected substantial hits, got {}", hits);
        assert!(misses > 500, "expected substantial misses, got {}", misses);
    }

    #[test]
    fn mesh_kdtree_intersect_parity() {
        // Build a deterministic 1,250+ triangle torus mesh plus straddling triangles
        let u_steps = 25usize;
        let v_steps = 25usize;
        let major_r = 2.0_f64;
        let minor_r = 0.7_f64;
        let point_and_normal = |ui: usize, vi: usize| {
            let theta = 2.0 * std::f64::consts::PI * (ui as f64) / (u_steps as f64);
            let phi = 2.0 * std::f64::consts::PI * (vi as f64) / (v_steps as f64);
            let (st, ct) = theta.sin_cos();
            let (sp, cp) = phi.sin_cos();
            let p = glm::vec3(
                (major_r + minor_r * cp) * ct,
                minor_r * sp,
                (major_r + minor_r * cp) * st,
            );
            let n = glm::vec3(cp * ct, sp, cp * st).normalize();
            (p, n)
        };

        let mut triangles = Vec::with_capacity(2 * u_steps * v_steps + 4);
        for u in 0..u_steps {
            for v in 0..v_steps {
                let (p00, n00) = point_and_normal(u, v);
                let (p10, n10) = point_and_normal((u + 1) % u_steps, v);
                let (p01, n01) = point_and_normal(u, (v + 1) % v_steps);
                let (p11, n11) = point_and_normal((u + 1) % u_steps, (v + 1) % v_steps);
                triangles.push(Triangle {
                    v1: p00,
                    v2: p10,
                    v3: p11,
                    n1: n00,
                    n2: n10,
                    n3: n11,
                });
                triangles.push(Triangle {
                    v1: p00,
                    v2: p11,
                    v3: p01,
                    n1: n00,
                    n2: n11,
                    n3: n01,
                });
            }
        }
        // Add large triangles that straddle multiple KD-tree split planes
        triangles.push(Triangle::from_vertices(
            glm::vec3(-3.0, -1.0, -3.0),
            glm::vec3(3.0, -1.0, -3.0),
            glm::vec3(0.0, -1.0, 3.0),
        ));
        triangles.push(Triangle::from_vertices(
            glm::vec3(-2.5, -0.5, 0.2),
            glm::vec3(2.5, 0.5, -0.2),
            glm::vec3(0.0, 1.2, 2.5),
        ));

        let mesh = Mesh::new(triangles.clone());
        let mut rng = StdRng::seed_from_u64(0xC0FF_EE42);
        let mut hit_count = 0usize;
        let mut miss_count = 0usize;

        for idx in 0..2000 {
            let ray = match idx % 5 {
                // Axis-aligned rays (zero components in dir)
                0 => {
                    let axis = (idx / 5) % 3;
                    let a = rng.gen_range(-3.0..3.0);
                    let b = rng.gen_range(-3.0..3.0);
                    let sign = if (idx / 15) % 2 == 0 { 1.0 } else { -1.0 };
                    match axis {
                        0 => Ray {
                            origin: glm::vec3(-5.0 * sign, a, b),
                            dir: glm::vec3(sign, 0.0, 0.0),
                        },
                        1 => Ray {
                            origin: glm::vec3(a, -5.0 * sign, b),
                            dir: glm::vec3(0.0, sign, 0.0),
                        },
                        _ => Ray {
                            origin: glm::vec3(a, b, -5.0 * sign),
                            dir: glm::vec3(0.0, 0.0, sign),
                        },
                    }
                }
                // Rays originating inside the mesh bounding box
                1 => {
                    let origin = rand_vec3(&mut rng, 2.5);
                    let dir = rand_vec3(&mut rng, 1.0).normalize();
                    Ray { origin, dir }
                }
                // Rays aimed from outside with negative and mixed directions
                _ => {
                    let origin = rand_vec3(&mut rng, 5.0);
                    let target = rand_vec3(&mut rng, 2.5);
                    let dir = (target - origin).normalize();
                    Ray { origin, dir }
                }
            };

            let t_min = if idx % 7 == 0 { 0.5 } else { 1e-12 };
            let init_t = if idx % 11 == 0 { 4.0 } else { f64::INFINITY };

            let mut rec_kd = HitRecord {
                time: init_t,
                normal: glm::vec3(0.0, 0.0, 0.0),
            };
            let hit_kd = mesh.intersect(&ray, t_min, &mut rec_kd);

            let mut rec_bf = HitRecord {
                time: init_t,
                normal: glm::vec3(0.0, 0.0, 0.0),
            };
            let mut hit_bf = false;
            for tri in &triangles {
                if reference_triangle_intersect(tri, &ray, t_min, &mut rec_bf) {
                    hit_bf = true;
                }
            }

            assert_eq!(hit_kd, hit_bf, "mesh hit/miss mismatch at ray {}", idx);
            if hit_kd {
                hit_count += 1;
                assert!(
                    (rec_kd.time - rec_bf.time).abs() <= 1e-10 * (1.0 + rec_bf.time.abs()),
                    "mesh time mismatch at ray {}: kd={} bf={}",
                    idx,
                    rec_kd.time,
                    rec_bf.time
                );
                assert!(
                    (rec_kd.normal - rec_bf.normal).magnitude() <= 1e-9,
                    "mesh normal mismatch at ray {}: kd={:?} bf={:?}",
                    idx,
                    rec_kd.normal,
                    rec_bf.normal
                );
            } else {
                miss_count += 1;
                assert_eq!(rec_kd.time, init_t);
            }
        }
        assert!(hit_count > 300, "expected hits, got {}", hit_count);
        assert!(miss_count > 100, "expected misses, got {}", miss_count);
    }
}
