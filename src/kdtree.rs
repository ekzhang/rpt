use rand::{distributions::Uniform, rngs::StdRng, Rng};
use std::sync::Arc;

use crate::shape::{HitRecord, Ray, Shape};

const SCORE_THRESHOLD: f64 = 0.85;

/// A geometric shape with a bounding box (needed for kd-tree intersections)
pub trait Bounded: Shape {
    /// Returns the shape's bounding box
    fn bounding_box(&self) -> BoundingBox;
}

impl<T: Bounded + ?Sized> Bounded for Box<T> {
    fn bounding_box(&self) -> BoundingBox {
        self.as_ref().bounding_box()
    }
}

impl<T: Bounded + ?Sized> Bounded for Arc<T> {
    fn bounding_box(&self) -> BoundingBox {
        self.as_ref().bounding_box()
    }
}

/// A 3D axis-aligned bounding box
#[derive(Copy, Clone, Debug)]
pub struct BoundingBox {
    /// The coordinates (x_min, y_min, z_min)
    pub p_min: glm::DVec3,
    /// The coordinates (x_max, y_max, z_max)
    pub p_max: glm::DVec3,
}

impl Default for BoundingBox {
    fn default() -> Self {
        BoundingBox {
            p_min: glm::vec3(f64::INFINITY, f64::INFINITY, f64::INFINITY),
            p_max: glm::vec3(-f64::INFINITY, -f64::INFINITY, -f64::INFINITY),
        }
    }
}

impl BoundingBox {
    /// Combine two bounding boxes together, to form their union
    pub fn merge(&self, other: &BoundingBox) -> BoundingBox {
        BoundingBox {
            p_min: glm::min2(&self.p_min, &other.p_min),
            p_max: glm::max2(&self.p_max, &other.p_max),
        }
    }

    /// Returns the minimum and maximum times of intersection with a ray
    pub fn intersect(&self, ray: &Ray) -> (f64, f64) {
        let inv_dir = glm::vec3(ray.dir.x.recip(), ray.dir.y.recip(), ray.dir.z.recip());
        self.intersect_inv(&ray.origin, &inv_dir)
    }

    #[inline]
    fn intersect_inv(&self, origin: &glm::DVec3, inv_dir: &glm::DVec3) -> (f64, f64) {
        let x1 = (self.p_min.x - origin.x) * inv_dir.x;
        let x2 = (self.p_max.x - origin.x) * inv_dir.x;
        let (x1, x2) = (f64::min(x1, x2), f64::max(x1, x2));
        let y1 = (self.p_min.y - origin.y) * inv_dir.y;
        let y2 = (self.p_max.y - origin.y) * inv_dir.y;
        let (y1, y2) = (f64::min(y1, y2), f64::max(y1, y2));
        let z1 = (self.p_min.z - origin.z) * inv_dir.z;
        let z2 = (self.p_max.z - origin.z) * inv_dir.z;
        let (z1, z2) = (f64::min(z1, z2), f64::max(z1, z2));
        (
            f64::max(f64::max(x1, y1), z1),
            f64::min(f64::min(x2, y2), z2),
        )
    }

    /// Splits the bounding box with respect to a plane
    pub fn split(&self, axis: usize, value: f64) -> (BoundingBox, BoundingBox) {
        let mut p_mid_max = self.p_max;
        p_mid_max[axis] = value;
        let mut p_mid_min = self.p_min;
        p_mid_min[axis] = value;
        (
            BoundingBox {
                p_min: self.p_min,
                p_max: p_mid_max,
            },
            BoundingBox {
                p_min: p_mid_min,
                p_max: self.p_max,
            },
        )
    }
}

/// A kd-tree based on bounding boxes, used to accelerate ray intersections
///
/// This is a simple implementation; we don't care about slight performance
/// optimizations from things like cache locality and packing structs into 8 bytes
/// (such as what's given in the PBRT book).
///
/// The tree construction & ray intersection code was largely adapted from
/// [fogleman/pt](https://github.com/fogleman/pt/blob/master/pt/tree.go).
/// Parts of the construction algorithm were also taken from PBRT, which helped
/// optimize the code by a few orders of magnitude.
#[derive(Clone)]
pub struct KdTree<T> {
    root: Box<KdNode>,
    objects: Vec<T>,
    bounds: BoundingBox,
}

impl<T: Bounded> KdTree<T> {
    /// Construct a new kd-tree from a collection of objects
    pub fn new(objects: Vec<T>) -> Self {
        let indices = (0..objects.len()).collect();
        let bounds = objects
            .iter()
            .map(T::bounding_box)
            .fold(BoundingBox::default(), |b1, b2| b1.merge(&b2));
        Self {
            root: construct(&objects, indices),
            objects,
            bounds,
        }
    }
}

impl<T: Bounded> Bounded for KdTree<T> {
    fn bounding_box(&self) -> BoundingBox {
        self.bounds
    }
}

impl<T: Bounded> Shape for KdTree<T> {
    fn intersect(&self, ray: &Ray, t_min: f64, record: &mut HitRecord) -> bool {
        let inv_dir = glm::vec3(ray.dir.x.recip(), ray.dir.y.recip(), ray.dir.z.recip());
        let (b_min, b_max) = self.bounds.intersect_inv(&ray.origin, &inv_dir);
        if f64::max(b_min, t_min) > f64::min(b_max, record.time) {
            // No potential for intersecting, even the broader bounding box
            return false;
        }
        self.intersect_subtree(&self.root, b_min, b_max, ray, &inv_dir, t_min, record)
    }

    fn sample(&self, target: &glm::DVec3, rng: &mut StdRng) -> (glm::DVec3, glm::DVec3, f64) {
        let num = self.objects.len();
        let index = rng.sample(Uniform::from(0..num));
        let (v, n, p) = self.objects[index].sample(target, rng);
        (v, n, p / (num as f64))
    }
}

impl<T: Bounded> KdTree<T> {
    /// Intersect the current ray with a given subtree.
    ///
    /// Guarantee: we always find the closest intersection in the current kd-cell, if any.
    #[allow(clippy::float_cmp, clippy::too_many_arguments)]
    fn intersect_subtree(
        &self,
        mut node: &KdNode,
        mut b_min: f64,
        b_max: f64,
        ray: &Ray,
        inv_dir: &glm::DVec3,
        mut t_min: f64,
        record: &mut HitRecord,
    ) -> bool {
        let mut hit = false;
        loop {
            let (t_split, first, second) = match node {
                KdNode::Leaf(indices) => {
                    // Try to intersect the ray with all objects in the node
                    for &index in indices {
                        if self.objects[index].intersect(ray, t_min, record) {
                            hit = true;
                        }
                    }
                    return hit;
                }
                KdNode::SplitX(value, left, right) => {
                    let t_split = (*value - ray.origin.x) * inv_dir.x;
                    let left_first =
                        (ray.origin.x < *value) || (ray.origin.x == *value && ray.dir.x <= 0.0);
                    if left_first {
                        (t_split, left, right)
                    } else {
                        (t_split, right, left)
                    }
                }
                KdNode::SplitY(value, left, right) => {
                    let t_split = (*value - ray.origin.y) * inv_dir.y;
                    let left_first =
                        (ray.origin.y < *value) || (ray.origin.y == *value && ray.dir.y <= 0.0);
                    if left_first {
                        (t_split, left, right)
                    } else {
                        (t_split, right, left)
                    }
                }
                KdNode::SplitZ(value, left, right) => {
                    let t_split = (*value - ray.origin.z) * inv_dir.z;
                    let left_first =
                        (ray.origin.z < *value) || (ray.origin.z == *value && ray.dir.z <= 0.0);
                    if left_first {
                        (t_split, left, right)
                    } else {
                        (t_split, right, left)
                    }
                }
            };

            if t_split > b_max.min(record.time) || t_split <= 0.0 {
                node = first;
            } else if t_split < b_min.max(t_min) {
                node = second;
            } else {
                if self.intersect_subtree(
                    first,
                    b_min,
                    b_max.min(t_split),
                    ray,
                    inv_dir,
                    t_min,
                    record,
                ) {
                    hit = true;
                    if record.time < t_split {
                        return true;
                    }
                }
                // We still might need to visit the second subtree, since the first
                // subtree might have discovered an intersection that lies outside of the
                // actual subtree bounding box itself, but is suboptimal.
                node = second;
                b_min = b_min.max(t_split);
                t_min = t_min.max(t_split);
            }
        }
    }
}

#[derive(Clone)]
enum KdNode {
    SplitX(f64, Box<KdNode>, Box<KdNode>),
    SplitY(f64, Box<KdNode>, Box<KdNode>),
    SplitZ(f64, Box<KdNode>, Box<KdNode>),
    /// Stores a vector of _indices_ into the objects buffer
    Leaf(Vec<usize>),
}

fn construct<T: Bounded>(objects: &[T], indices: Vec<usize>) -> Box<KdNode> {
    if indices.len() < 16 {
        return Box::new(KdNode::Leaf(indices));
    }
    let (mut xs, mut ys, mut zs) = (Vec::new(), Vec::new(), Vec::new());
    let mut bboxs = Vec::new();
    for &index in indices.iter() {
        let bbox = objects[index].bounding_box();
        xs.push(bbox.p_min.x);
        xs.push(bbox.p_max.x);
        ys.push(bbox.p_min.y);
        ys.push(bbox.p_max.y);
        zs.push(bbox.p_min.z);
        zs.push(bbox.p_max.z);
        bboxs.push(bbox);
    }
    let float_cmp = |a: &f64, b: &f64| a.partial_cmp(b).unwrap();
    xs.sort_by(float_cmp);
    ys.sort_by(float_cmp);
    zs.sort_by(float_cmp);
    let (mx, my, mz) = (median(&xs), median(&ys), median(&zs));

    let partition_score = |dim: usize, value: f64| {
        let (mut left, mut right) = (0usize, 0usize);
        for bbox in &bboxs {
            if bbox.p_min[dim] <= value {
                left += 1;
            }
            if bbox.p_max[dim] >= value {
                right += 1;
            }
        }
        left.max(right)
    };

    let partition = |dim: usize, value: f64| {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for (i, &index) in indices.iter().enumerate() {
            if bboxs[i].p_min[dim] <= value {
                left.push(index);
            }
            if bboxs[i].p_max[dim] >= value {
                right.push(index);
            }
        }
        (left, right)
    };

    let sx = partition_score(0, mx);
    let sy = partition_score(1, my);
    let sz = partition_score(2, mz);
    let threshold = (indices.len() as f64 * SCORE_THRESHOLD) as usize;
    if sx.min(sy).min(sz) >= threshold {
        // The split isn't worth it, so we just make this a leaf node
        Box::new(KdNode::Leaf(indices))
    } else {
        let mut split_dir = -1;

        // First try the direction with maximum extent
        let bounds = bboxs
            .iter()
            .fold(BoundingBox::default(), |b1, b2| b1.merge(&b2));
        let extent = bounds.p_max - bounds.p_min;
        if extent.x > extent.y && extent.x > extent.z {
            if sx < threshold {
                split_dir = 0;
            }
        } else if extent.y > extent.z {
            if sy < threshold {
                split_dir = 1;
            }
        } else if sz < threshold {
            split_dir = 2;
        }

        // Then, try any split direction, with best possible score
        if split_dir == -1 {
            if sx < sy && sx < sz {
                split_dir = 0;
            } else if sy < sz {
                split_dir = 1;
            } else {
                split_dir = 2;
            }
        }

        if split_dir == 0 {
            let (left, right) = partition(0, mx);
            Box::new(KdNode::SplitX(
                mx,
                construct(objects, left),
                construct(objects, right),
            ))
        } else if split_dir == 1 {
            let (left, right) = partition(1, my);
            Box::new(KdNode::SplitY(
                my,
                construct(objects, left),
                construct(objects, right),
            ))
        } else {
            assert!(split_dir == 2);
            let (left, right) = partition(2, mz);
            Box::new(KdNode::SplitZ(
                mz,
                construct(objects, left),
                construct(objects, right),
            ))
        }
    }
}

fn median(sorted_array: &[f64]) -> f64 {
    assert!(!sorted_array.is_empty());
    if sorted_array.len() % 2 == 1 {
        sorted_array[sorted_array.len() / 2]
    } else {
        let mid = sorted_array.len() / 2;
        (sorted_array[mid] + sorted_array[mid - 1]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Triangle;
    use rand::SeedableRng;

    fn reference_bbox_intersect(bbox: &BoundingBox, ray: &Ray) -> (f64, f64) {
        let x1 = (bbox.p_min.x - ray.origin.x) / ray.dir.x;
        let x2 = (bbox.p_max.x - ray.origin.x) / ray.dir.x;
        let (x1, x2) = (f64::min(x1, x2), f64::max(x1, x2));
        let y1 = (bbox.p_min.y - ray.origin.y) / ray.dir.y;
        let y2 = (bbox.p_max.y - ray.origin.y) / ray.dir.y;
        let (y1, y2) = (f64::min(y1, y2), f64::max(y1, y2));
        let z1 = (bbox.p_min.z - ray.origin.z) / ray.dir.z;
        let z2 = (bbox.p_max.z - ray.origin.z) / ray.dir.z;
        let (z1, z2) = (f64::min(z1, z2), f64::max(z1, z2));
        (
            f64::max(f64::max(x1, y1), z1),
            f64::min(f64::min(x2, y2), z2),
        )
    }

    #[test]
    fn bounding_box_intersect_parity_randomized() {
        let mut rng = StdRng::seed_from_u64(0xAABB_1234);
        let mut hits = 0usize;
        let mut misses = 0usize;

        for idx in 0..5000 {
            let a = glm::vec3(
                rng.gen_range(-10.0..10.0),
                rng.gen_range(-10.0..10.0),
                rng.gen_range(-10.0..10.0),
            );
            let b = glm::vec3(
                rng.gen_range(-10.0..10.0),
                rng.gen_range(-10.0..10.0),
                rng.gen_range(-10.0..10.0),
            );
            let bbox = BoundingBox {
                p_min: glm::min2(&a, &b),
                p_max: glm::max2(&a, &b),
            };
            let origin = glm::vec3(
                rng.gen_range(-15.0..15.0),
                rng.gen_range(-15.0..15.0),
                rng.gen_range(-15.0..15.0),
            );
            let dir = if idx % 2 == 0 {
                let target = glm::vec3(
                    rng.gen_range(bbox.p_min.x..=bbox.p_max.x),
                    rng.gen_range(bbox.p_min.y..=bbox.p_max.y),
                    rng.gen_range(bbox.p_min.z..=bbox.p_max.z),
                );
                target - origin
            } else {
                glm::vec3(
                    rng.gen_range(-2.0..2.0),
                    rng.gen_range(-2.0..2.0),
                    rng.gen_range(-2.0..2.0),
                )
            };
            let ray = Ray { origin, dir };
            if ray.dir.x.abs() < 1e-6 || ray.dir.y.abs() < 1e-6 || ray.dir.z.abs() < 1e-6 {
                continue;
            }

            let (r_min, r_max) = reference_bbox_intersect(&bbox, &ray);
            let (o_min, o_max) = bbox.intersect(&ray);
            let inv_dir = glm::vec3(ray.dir.x.recip(), ray.dir.y.recip(), ray.dir.z.recip());
            let (i_min, i_max) = bbox.intersect_inv(&ray.origin, &inv_dir);

            assert_eq!(o_min.to_bits(), i_min.to_bits());
            assert_eq!(o_max.to_bits(), i_max.to_bits());

            let tol_min = 1e-12 * (1.0 + r_min.abs());
            let tol_max = 1e-12 * (1.0 + r_max.abs());
            assert!(
                (o_min - r_min).abs() <= tol_min,
                "b_min mismatch at {}: opt={} ref={}",
                idx,
                o_min,
                r_min
            );
            assert!(
                (o_max - r_max).abs() <= tol_max,
                "b_max mismatch at {}: opt={} ref={}",
                idx,
                o_max,
                r_max
            );

            if o_min <= o_max {
                hits += 1;
            } else {
                misses += 1;
            }
        }
        assert!(hits > 500 && misses > 500);
    }

    #[test]
    fn bounding_box_intersect_zero_dir_and_edge_cases() {
        let bbox = BoundingBox {
            p_min: glm::vec3(-1.0, -2.0, -3.0),
            p_max: glm::vec3(1.0, 2.0, 3.0),
        };

        let cases = [
            // Axis-aligned rays with +0.0 and -0.0 components, origin inside slab
            Ray {
                origin: glm::vec3(0.0, 0.0, -5.0),
                dir: glm::vec3(0.0, 0.0, 1.0),
            },
            Ray {
                origin: glm::vec3(0.0, 0.0, 5.0),
                dir: glm::vec3(-0.0, -0.0, -1.0),
            },
            // Origin strictly outside zero-dir slab -> miss
            Ray {
                origin: glm::vec3(2.0, 0.0, -5.0),
                dir: glm::vec3(0.0, 0.0, 1.0),
            },
            Ray {
                origin: glm::vec3(-2.0, 0.0, -5.0),
                dir: glm::vec3(-0.0, 0.0, 1.0),
            },
            // Origin strictly on slab boundary with zero dir (0/0 vs 0*inf NaN edge case)
            Ray {
                origin: glm::vec3(-1.0, 0.0, -5.0),
                dir: glm::vec3(0.0, 0.0, 1.0),
            },
            Ray {
                origin: glm::vec3(1.0, 2.0, -5.0),
                dir: glm::vec3(-0.0, 0.0, 1.0),
            },
        ];

        for (idx, ray) in cases.iter().enumerate() {
            let (r_min, r_max) = reference_bbox_intersect(&bbox, ray);
            let (o_min, o_max) = bbox.intersect(ray);
            assert_eq!(
                o_min.is_nan(),
                r_min.is_nan(),
                "case {} b_min NaN mismatch",
                idx
            );
            assert_eq!(
                o_max.is_nan(),
                r_max.is_nan(),
                "case {} b_max NaN mismatch",
                idx
            );
            if !r_min.is_nan() {
                assert_eq!(o_min, r_min, "case {} b_min mismatch", idx);
            }
            if !r_max.is_nan() {
                assert_eq!(o_max, r_max, "case {} b_max mismatch", idx);
            }
        }

        // Flat 2D box with coplanar ray
        let flat = BoundingBox {
            p_min: glm::vec3(-1.0, -1.0, 0.0),
            p_max: glm::vec3(1.0, 1.0, 0.0),
        };
        let coplanar = Ray {
            origin: glm::vec3(-2.0, 0.0, 0.0),
            dir: glm::vec3(1.0, 0.0, 0.0),
        };
        assert_eq!(
            flat.intersect(&coplanar),
            reference_bbox_intersect(&flat, &coplanar)
        );
        assert_eq!(flat.intersect(&coplanar), (1.0, 3.0));

        // Empty default bounding box
        let empty = BoundingBox::default();
        let ray = Ray {
            origin: glm::vec3(0.0, 0.0, 0.0),
            dir: glm::vec3(1.0, -1.0, 0.5),
        };
        assert_eq!(
            empty.intersect(&ray),
            reference_bbox_intersect(&empty, &ray)
        );
    }

    #[test]
    fn kdtree_empty_and_split_plane_rays() {
        let empty: KdTree<Triangle> = KdTree::new(Vec::new());
        let ray = Ray {
            origin: glm::vec3(0.0, 0.0, 5.0),
            dir: glm::vec3(0.0, 0.0, -1.0),
        };
        let mut rec = HitRecord::new();
        assert!(!empty.intersect(&ray, 1e-12, &mut rec));

        // Build a grid of 64 triangles so the KD-tree splits along x=0 and y=0
        let mut tris = Vec::new();
        for ix in -4..4 {
            for iy in -4..4 {
                let x = ix as f64;
                let y = iy as f64;
                tris.push(Triangle::from_vertices(
                    glm::vec3(x, y, 0.0),
                    glm::vec3(x + 1.0, y, 0.0),
                    glm::vec3(x + 1.0, y + 1.0, 0.0),
                ));
                tris.push(Triangle::from_vertices(
                    glm::vec3(x, y, 0.0),
                    glm::vec3(x + 1.0, y + 1.0, 0.0),
                    glm::vec3(x, y + 1.0, 0.0),
                ));
            }
        }
        let tree = KdTree::new(tris);

        // Ray lying directly on the x=0 and y=0 split planes with dir.x=0, dir.y=0
        let on_split = Ray {
            origin: glm::vec3(0.0, 0.0, 3.0),
            dir: glm::vec3(0.0, 0.0, -1.0),
        };
        let mut rec = HitRecord::new();
        assert!(tree.intersect(&on_split, 1e-12, &mut rec));
        assert!((rec.time - 3.0).abs() < 1e-12);
        assert!(rec.time.is_finite());
        assert!((rec.normal.z.abs() - 1.0).abs() < 1e-12);
    }
}
