//! 64-byte Cache-Line-Aligned Binary Wire ABI (`RT3D` = `0x5254_3344`) & Orthogonal Subdomain Arena.
//!
//! Mirrors `agent-core/rattle-arena/src/arena.rt` and `specs/Lib.antt` 1-to-1 so the cross-platform
//! Rust control plane and the `x86-64 Linux` Rattle daemon exchange zero-bloat fixed headers over
//! `AF_UNIX` + `memfd`/`/dev/shm`, SSH stdio pipes, or Colab `/dev/shm`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;

pub const WIRE_MAGIC: u32 = 0x5254_3344; // "RT3D"
pub const WIRE_HEADER_LEN: usize = 64;

pub const FLAG_HAS_SHM_FD: u16 = 1 << 0;
pub const FLAG_SPEC_LOCKED: u16 = 1 << 1;
pub const FLAG_READ_ONLY: u16 = 1 << 2;

#[repr(u16)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireOpCode {
    EvaluateArtifact = 0x0001,
    SolveMotionOrRouting = 0x0002,
    PackCloudPayload = 0x0003,
    ForkSpeculativeBranch = 0x0004,
    CommitSpeculativeWinner = 0x0005,
    AuditGroundTruth = 0x0006,
}

impl WireOpCode {
    pub fn from_u16(v: u16) -> Option<Self> {
        match v {
            0x0001 => Some(Self::EvaluateArtifact),
            0x0002 => Some(Self::SolveMotionOrRouting),
            0x0003 => Some(Self::PackCloudPayload),
            0x0004 => Some(Self::ForkSpeculativeBranch),
            0x0005 => Some(Self::CommitSpeculativeWinner),
            0x0006 => Some(Self::AuditGroundTruth),
            _ => None,
        }
    }
}

/// Exact 64-byte fixed binary frame header matching Section 4.2 of the architecture spec.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rt3dWireHeader {
    pub magic: u32,
    pub op_code: u16,
    pub flags: u16,
    pub space_id: u64,
    pub expected_epoch: u64,
    pub shm_byte_offset: u64,
    pub shm_byte_len: u64,
    pub spec_blake3_prefix: [u8; 16],
    pub potential_score: f64,
}

impl Rt3dWireHeader {
    pub fn new(op: WireOpCode, space_id: u64, expected_epoch: u64, spec_hash: &[u8; 32]) -> Self {
        let mut prefix = [0u8; 16];
        prefix.copy_from_slice(&spec_hash[..16]);
        Self {
            magic: WIRE_MAGIC,
            op_code: op as u16,
            flags: FLAG_SPEC_LOCKED,
            space_id,
            expected_epoch,
            shm_byte_offset: 0,
            shm_byte_len: 0,
            spec_blake3_prefix: prefix,
            potential_score: 0.0,
        }
    }

    pub fn to_le_bytes(&self) -> [u8; WIRE_HEADER_LEN] {
        let mut buf = [0u8; WIRE_HEADER_LEN];
        buf[0..4].copy_from_slice(&self.magic.to_le_bytes());
        buf[4..6].copy_from_slice(&self.op_code.to_le_bytes());
        buf[6..8].copy_from_slice(&self.flags.to_le_bytes());
        buf[8..16].copy_from_slice(&self.space_id.to_le_bytes());
        buf[16..24].copy_from_slice(&self.expected_epoch.to_le_bytes());
        buf[24..32].copy_from_slice(&self.shm_byte_offset.to_le_bytes());
        buf[32..40].copy_from_slice(&self.shm_byte_len.to_le_bytes());
        buf[40..56].copy_from_slice(&self.spec_blake3_prefix);
        buf[56..64].copy_from_slice(&self.potential_score.to_le_bytes());
        buf
    }

    pub fn from_le_bytes(buf: &[u8; WIRE_HEADER_LEN]) -> Result<Self, &'static str> {
        let magic = u32::from_le_bytes(buf[0..4].try_into().unwrap());
        if magic != WIRE_MAGIC {
            return Err("Invalid RT3D wire magic");
        }
        let mut spec_blake3_prefix = [0u8; 16];
        spec_blake3_prefix.copy_from_slice(&buf[40..56]);
        Ok(Self {
            magic,
            op_code: u16::from_le_bytes(buf[4..6].try_into().unwrap()),
            flags: u16::from_le_bytes(buf[6..8].try_into().unwrap()),
            space_id: u64::from_le_bytes(buf[8..16].try_into().unwrap()),
            expected_epoch: u64::from_le_bytes(buf[16..24].try_into().unwrap()),
            shm_byte_offset: u64::from_le_bytes(buf[24..32].try_into().unwrap()),
            shm_byte_len: u64::from_le_bytes(buf[32..40].try_into().unwrap()),
            spec_blake3_prefix,
            potential_score: f64::from_le_bytes(buf[56..64].try_into().unwrap()),
        })
    }
}

/// Three orthogonal state subdomains generalized across 3D Studio, PCB EDA, and Blood Vibe Coding:
/// - `domain = 0`: Structural Topology / Netlist / Type & Service Spec
/// - `domain = 1`: Motion Keyframes / Trace Routing / Code Implementation
/// - `domain = 2`: Materials & Lighting / DRC Rules / Deterministic Test Mocks
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubdomainEpochs {
    pub topo_epoch: u64,
    pub track_epoch: u64,
    pub mat_epoch: u64,
}

impl SubdomainEpochs {
    pub fn composite_epoch(&self) -> u64 {
        self.topo_epoch
            .saturating_add(self.track_epoch)
            .saturating_add(self.mat_epoch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommitOutcome {
    Committed(SubdomainEpochs),
    ShiftedRequiresReconcile {
        current: SubdomainEpochs,
        conflicting_domain: u8,
        explanation: String,
    },
}

/// Exact Rust mirror of `try_commit_subdomain` in `agent-core/rattle-arena/src/arena.rt`.
pub fn try_commit_subdomain(
    domain: u8,
    base: SubdomainEpochs,
    current: SubdomainEpochs,
) -> CommitOutcome {
    match domain {
        0 => {
            if base.topo_epoch == current.topo_epoch {
                CommitOutcome::Committed(SubdomainEpochs {
                    topo_epoch: current.topo_epoch + 1,
                    ..current
                })
            } else {
                CommitOutcome::ShiftedRequiresReconcile {
                    current,
                    conflicting_domain: 0,
                    explanation: format!(
                        "Structural topology shifted ({} -> {}); inspect latest AABB/anchors before overwriting.",
                        base.topo_epoch, current.topo_epoch
                    ),
                }
            }
        }
        1 => {
            if base.track_epoch == current.track_epoch && base.topo_epoch == current.topo_epoch {
                CommitOutcome::Committed(SubdomainEpochs {
                    track_epoch: current.track_epoch + 1,
                    ..current
                })
            } else if base.topo_epoch != current.topo_epoch {
                CommitOutcome::ShiftedRequiresReconcile {
                    current,
                    conflicting_domain: 0,
                    explanation: format!(
                        "Underlying topology shifted ({} -> {}) while solving motion/routing; re-audit swept clearance.",
                        base.topo_epoch, current.topo_epoch
                    ),
                }
            } else {
                CommitOutcome::ShiftedRequiresReconcile {
                    current,
                    conflicting_domain: 1,
                    explanation: format!(
                        "Concurrent motion/routing track edit detected ({} -> {}).",
                        base.track_epoch, current.track_epoch
                    ),
                }
            }
        }
        _ => {
            if base.mat_epoch == current.mat_epoch {
                CommitOutcome::Committed(SubdomainEpochs {
                    mat_epoch: current.mat_epoch + 1,
                    ..current
                })
            } else {
                CommitOutcome::ShiftedRequiresReconcile {
                    current,
                    conflicting_domain: 2,
                    explanation: format!(
                        "Concurrent material/rule edit detected ({} -> {}).",
                        base.mat_epoch, current.mat_epoch
                    ),
                }
            }
        }
    }
}

/// Low-memory shared in-process Arena coordinator supporting `< 1 ms` speculative branch forks
/// for Tier-3 Best-of-M Arena Tournaments.
#[derive(Debug, Default)]
pub struct SharedSceneArena {
    spaces: RwLock<HashMap<u64, SpaceSnapshot>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpaceSnapshot {
    pub epochs: SubdomainEpochs,
    pub locked_spec_hash: Option<[u8; 32]>,
    pub primary_source: String,
    pub track_overlay_json: String,
    pub material_overlay_json: String,
    pub human_locked_anchors: Vec<String>,
    pub last_potential: f64,
}

impl SharedSceneArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_init(&self, space_id: u64) -> SpaceSnapshot {
        let mut guard = self.spaces.write().unwrap();
        guard.entry(space_id).or_default().clone()
    }

    pub fn lock_spec(&self, space_id: u64, spec_content: &str) -> [u8; 32] {
        let hash = *blake3::hash(spec_content.as_bytes()).as_bytes();
        let mut guard = self.spaces.write().unwrap();
        let entry = guard.entry(space_id).or_default();
        entry.locked_spec_hash = Some(hash);
        hash
    }

    /// Forks `m` isolated copy-on-write candidate snapshots for Tier-3 speculative tournament.
    pub fn fork_speculative_branches(&self, space_id: u64, m: usize) -> Vec<SpaceSnapshot> {
        let base = self.get_or_init(space_id);
        (0..m.clamp(1, 5)).map(|_| base.clone()).collect()
    }

    pub fn commit_subdomain_mutation(
        &self,
        space_id: u64,
        domain: u8,
        base_epochs: SubdomainEpochs,
        new_payload: &str,
        new_potential: f64,
    ) -> CommitOutcome {
        let mut guard = self.spaces.write().unwrap();
        let slot = guard.entry(space_id).or_default();
        match try_commit_subdomain(domain, base_epochs, slot.epochs) {
            CommitOutcome::Committed(next_epochs) => {
                slot.epochs = next_epochs;
                match domain {
                    0 => slot.primary_source = new_payload.to_string(),
                    1 => slot.track_overlay_json = new_payload.to_string(),
                    _ => slot.material_overlay_json = new_payload.to_string(),
                }
                slot.last_potential = new_potential;
                CommitOutcome::Committed(next_epochs)
            }
            shifted => shifted,
        }
    }

    /// Atomically promotes the winning speculative branch back to the main space trunk.
    pub fn promote_speculative_winner(&self, space_id: u64, mut winner: SpaceSnapshot) {
        let mut guard = self.spaces.write().unwrap();
        let slot = guard.entry(space_id).or_default();
        winner.epochs.topo_epoch = slot.epochs.topo_epoch + 1;
        *slot = winner;
    }
}
