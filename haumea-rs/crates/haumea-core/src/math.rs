use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}

/// SA-MP Euler angles in degrees applied in `R = Rz * Rx * Ry` order
/// (Y roll first, then X pitch, then Z yaw), matching `haumea.cpp:1220-1252`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RotationDegrees {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl RotationDegrees {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}

/// RenderWare conjugated quaternion as stored in GTA SA IPLs and `ObjectInst::m_rotation`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RwQuat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Default for RwQuat {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        }
    }
}

impl RwQuat {
    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self { x, y, z, w }
    }

    pub fn normalized(self) -> Self {
        let len = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if len > 1e-12 {
            Self::new(self.x / len, self.y / len, self.z / len, self.w / len)
        } else {
            Self::default()
        }
    }

    /// Returns the world-space (unconjugated) unit quaternion `[x, y, z, w]` for Three.js/WebGL.
    pub fn to_world_quat(self) -> [f64; 4] {
        let q = self.normalized();
        [-q.x, -q.y, -q.z, q.w]
    }
}

/// Right-handed Z-up orthonormal basis (`right`, `up`, `at` columns).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Basis3 {
    pub right: Vec3,
    pub up: Vec3,
    pub at: Vec3,
}

/// Builds the rotation basis matching `MakeObjectRotationDegrees` (`haumea.cpp:1240-1252`).
pub fn rotation_degrees_to_basis(deg: RotationDegrees) -> Basis3 {
    let (sx, cx) = deg.x.to_radians().sin_cos();
    let (sy, cy) = deg.y.to_radians().sin_cos();
    let (sz, cz) = deg.z.to_radians().sin_cos();

    let right = Vec3::new(cz * cy - sz * sx * sy, cz * sx * sy + sz * cy, -sy * cx);
    let up = Vec3::new(-sz * cx, cz * cx, sx);
    let at = Vec3::new(sz * sx * cy + cz * sy, sz * sy - cz * sx * cy, cy * cx);

    Basis3 { right, up, at }
}

/// Extracts the RenderWare conjugated quaternion from an orthonormal basis (`haumea.cpp:952-993`).
pub fn basis_to_rw_quat(b: Basis3) -> RwQuat {
    let m00 = b.right.x;
    let m01 = b.up.x;
    let m02 = b.at.x;
    let m10 = b.right.y;
    let m11 = b.up.y;
    let m12 = b.at.y;
    let m20 = b.right.z;
    let m21 = b.up.z;
    let m22 = b.at.z;

    let trace = m00 + m11 + m22;
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        ((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        (0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        ((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        ((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    };

    // RenderWare / GTA SA stores the conjugate quaternion.
    RwQuat::new(-x, -y, -z, w).normalized()
}

pub fn rotation_degrees_to_rw_quat(deg: RotationDegrees) -> RwQuat {
    basis_to_rw_quat(rotation_degrees_to_basis(deg))
}

/// Converts a stored RW conjugated quaternion to the world rotation basis (`objectinst.cpp:861`).
pub fn rw_quat_to_basis(q: RwQuat) -> Basis3 {
    let [x, y, z, w] = q.to_world_quat();
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;

    Basis3 {
        right: Vec3::new(1.0 - 2.0 * (yy + zz), 2.0 * (xy + wz), 2.0 * (xz - wy)),
        up: Vec3::new(2.0 * (xy - wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz + wx)),
        at: Vec3::new(2.0 * (xz + wy), 2.0 * (yz - wx), 1.0 - 2.0 * (xx + yy)),
    }
}

/// Extracts SA-MP Euler angles (`Rz * Rx * Ry`) matching `GetObjectRotationDegrees` (`haumea.cpp:1220-1237`).
pub fn rw_quat_to_rotation_degrees(q: RwQuat) -> RotationDegrees {
    let b = rw_quat_to_basis(q);
    let sin_x = b.up.z.clamp(-1.0, 1.0);
    let rx = sin_x.asin();

    let (ry, rz) = if sin_x.abs() < 0.99999 {
        ((-b.right.z).atan2(b.at.z), (-b.up.x).atan2(b.up.y))
    } else {
        (0.0, b.right.y.atan2(b.right.x))
    };

    RotationDegrees::new(rx.to_degrees(), ry.to_degrees(), rz.to_degrees())
}

/// Applies GTA SA's native IPL heading-only quirk (`objectinst.cpp:847-859`):
/// when `|q.x| <= 0.05 && |q.y| <= 0.05`, GTA SA ignores small X/Y tilt and rotates strictly around Z.
pub fn ipl_quat_to_world_quat(q: RwQuat) -> [f64; 4] {
    if q.x.abs() <= 0.05 && q.y.abs() <= 0.05 {
        let heading = q.w.clamp(-1.0, 1.0).acos() * if q.z < 0.0 { 2.0 } else { -2.0 };
        let (s, c) = (heading * 0.5).sin_cos();
        [0.0, 0.0, s, c]
    } else {
        q.to_world_quat()
    }
}
