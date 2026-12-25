//! OmniRattle Universal Domain Cartridge SPI (`DomainCartridge`).
//!
//! Decouples the MiniMax Code (`arXiv:2612.13801`) + Rattle Formal Dense Incentive Agent Core
//! from specific engineering domains. Ships with `3d-studio` (powered by Rattle-built `bndrwe/bob`
//! + Colab Multi-GPU) as the default active cartridge, while natively supporting `pcb-eda` and
//! `vibe-blood` (`anomalyco/blood`) cartridges without touching core harness code.

pub mod fabric;
pub mod incentive;
pub mod wire_abi;

use async_trait::async_trait;
use incentive::StatePotentialComponents;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityTag {
    /// Requires top-tier spatial proportion, lighting mood, composition & visual design intuition
    /// -> Locked to `gpt-6.3-astra` or `claude-opus-5-5` / `claude-opus-5-6` when `aesthetic_protection_lock` is ON.
    SpatialAesthetics,
    /// Cinematography, motion timing, camera curves & character performance easing.
    CinematographyMotion,
    /// Formal `AnTT` theorem proving, loop invariants & algebraic boundary closing.
    FormalTheoremProving,
    /// Fast read-only catalog, scene tree, netlist, or repository indexing.
    BoundedExploration,
    /// Zero-trust adversarial deliverable inspection.
    AdversarialVerification,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactHandle {
    pub space_id: u64,
    pub epoch: u64,
    pub primary_script: String,
    pub exported_glb_or_artifact: Option<PathBuf>,
    pub preview_image_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CartridgeEvalDiff {
    pub ok: bool,
    pub elapsed_ms: u64,
    /// Compact decision-scoped 1-line-per-entity observation (`arXiv:2612.13801` §3.6, `0.10x` footprint).
    pub compact_observation: String,
    /// Post-action semantic diff (`+part`, `~bbox`, `-leak`, `!gap_warning`).
    pub semantic_diff: Vec<String>,
    /// Actionable compiler / topology warnings with exact line/column or coordinates.
    pub warnings: Vec<String>,
    /// Quantitative potential vector driving $r_t = \beta(\gamma \Phi_t - \Phi_{t-1})$.
    pub potential: StatePotentialComponents,
    /// Generated live artifact paths (e.g., `.glb` for Three.js co-editing, `400px` preview `.png`).
    pub artifact: Option<ArtifactHandle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateVerdict {
    pub passed: bool,
    /// Normalized verifier quality score $q(x; s) \in [0.0, 1.0]$.
    pub quality_score: f64,
    pub math_proof_verified: bool,
    pub domain_invariants_verified: bool,
    pub failed_criteria: Vec<String>,
    pub certificate_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CartridgeDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub is_default: bool,
    pub status: &'static str,
    pub primary_language: &'static str,
    pub canvas_kind: &'static str,
}

/// Universal 5-Tuple Pluggable Domain Cartridge Contract.
#[async_trait]
pub trait DomainCartridge: Send + Sync + 'static {
    fn descriptor(&self) -> CartridgeDescriptor;

    /// 1. Progressive domain specification disclosure (e.g., `bob spec` ~1,000 tokens core,
    /// loading `materials`, `rig`, `anim`, `sculta` only on demand to preserve prefix cache).
    async fn progressive_spec(&self, topic: Option<&str>) -> Result<String, String>;

    /// 2. Orthogonal subdomain names for non-clashing multi-agent concurrency (`Scene-Shifting`).
    fn orthogonal_subdomains(&self) -> &'static [&'static str];

    /// 3. Millisecond/sub-second deterministic evaluation & potential oracle $\Phi_{\mathrm{domain}}(s_t)$.
    async fn evaluate_and_score_potential(
        &self,
        space_id: u64,
        script_or_patch: &str,
        generate_preview: bool,
        output_dir: &std::path::Path,
    ) -> Result<CartridgeEvalDiff, String>;

    /// 4. Capability tags required by a subtask kind (drives Aesthetic Protection Lock routing).
    fn required_capability_tags(&self, subtask_kind: &str) -> Vec<CapabilityTag>;

    /// 5. Zero-trust adversarial pre-delivery gate before user closure or expensive cloud dispatch.
    async fn run_adversarial_final_gate(
        &self,
        raw_goal: &str,
        artifact: &ArtifactHandle,
    ) -> Result<GateVerdict, String>;
}

#[derive(Default)]
pub struct CartridgeRegistry {
    cartridges: HashMap<String, Arc<dyn DomainCartridge>>,
    default_id: String,
}

impl CartridgeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, cartridge: Arc<dyn DomainCartridge>) {
        let desc = cartridge.descriptor();
        if desc.is_default || self.default_id.is_empty() {
            self.default_id = desc.id.to_string();
        }
        self.cartridges.insert(desc.id.to_string(), cartridge);
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn DomainCartridge>> {
        self.cartridges.get(id).cloned()
    }

    pub fn default_cartridge(&self) -> Option<Arc<dyn DomainCartridge>> {
        self.get(&self.default_id)
    }

    pub fn list_descriptors(&self) -> Vec<CartridgeDescriptor> {
        let mut list: Vec<_> = self.cartridges.values().map(|c| c.descriptor()).collect();
        list.sort_by_key(|d| (!d.is_default, d.id));
        list
    }
}

#[cfg(test)]
mod tests {
    use super::incentive::*;
    use super::wire_abi::*;

    #[test]
    fn wire_header_roundtrip_is_exact_64_bytes() {
        let spec_hash = *blake3::hash(b"specs/GeometrySpec.antt").as_bytes();
        let mut hdr = Rt3dWireHeader::new(WireOpCode::EvaluateArtifact, 42, 7, &spec_hash);
        hdr.shm_byte_len = 16384;
        hdr.potential_score = -4.5;

        let bytes = hdr.to_le_bytes();
        assert_eq!(bytes.len(), 64);
        let decoded = Rt3dWireHeader::from_le_bytes(&bytes).expect("valid RT3D header");
        assert_eq!(decoded, hdr);
    }

    #[test]
    fn orthogonal_subdomains_commit_without_false_clashes() {
        let base = SubdomainEpochs {
            topo_epoch: 3,
            track_epoch: 5,
            mat_epoch: 2,
        };
        // Worker A updates topology -> topo_epoch becomes 4
        let CommitOutcome::Committed(after_topo) = try_commit_subdomain(0, base, base) else {
            panic!("topo commit must succeed");
        };
        assert_eq!(after_topo.topo_epoch, 4);

        // Worker B (holding older topo_epoch=3) updates Material (domain=2) -> succeeds orthogonally!
        let CommitOutcome::Committed(after_mat) = try_commit_subdomain(2, base, after_topo) else {
            panic!("orthogonal material commit must not clash with topology");
        };
        assert_eq!(after_mat.mat_epoch, 3);

        // Worker C (holding older topo_epoch=3) updates Motion Track (domain=1) -> shifted! Must re-audit swept AABB
        match try_commit_subdomain(1, base, after_mat) {
            CommitOutcome::ShiftedRequiresReconcile {
                conflicting_domain, ..
            } => assert_eq!(conflicting_domain, 0),
            _ => panic!("motion track must reconcile when underlying topology shifted"),
        }
    }

    #[test]
    fn potential_reward_blocks_cheats_and_prevents_rushed_failure() {
        let cfg = IncentivePolicyConfig::default();
        let mut tracker = TrajectoryIncentiveTracker::new(cfg.clone(), -30.0);

        // Total possible cost penalty over all 28 steps is strictly < 50% of terminal acceptance bonus
        let max_total_penalty = tracker.max_per_step_cost_penalty() * (cfg.max_steps as f64);
        assert!(max_total_penalty < 0.5 * (cfg.beta_qed + cfg.beta_accept));

        // 3 stagnant steps trigger Tier-1 tactic hint, then Tier-2 model escalation, then Tier-3 speculative fork
        let (_, a1) = tracker.record_step(-30.0, 0.01, false, false, "WT=NO open_at [0,0,1]");
        assert_eq!(a1, OnlineEscalationAction::ContinueNormal);
        let (_, a2) = tracker.record_step(-30.0, 0.01, false, false, "WT=NO open_at [0,0,1]");
        assert_eq!(a2, OnlineEscalationAction::ContinueNormal);
        let (_, a3) = tracker.record_step(-30.0, 0.01, false, false, "WT=NO open_at [0,0,1]");
        assert!(matches!(a3, OnlineEscalationAction::Tier1InjectTacticHint(_)));

        let (_, a4) = tracker.record_step(-30.0, 0.01, false, false, "WT=NO open_at [0,0,1]");
        assert_eq!(a4, OnlineEscalationAction::Tier2EscalateModelInPlace);

        let (_, a5) = tracker.record_step(-30.0, 0.01, false, false, "WT=NO open_at [0,0,1]");
        assert_eq!(
            a5,
            OnlineEscalationAction::Tier3RunSpeculativeArenaFork { branches: 3 }
        );

        // Anti-cheat catches Rattle proof bypass
        assert!(scan_for_reward_hacking("rattle_binary(proved = False)", None, None).is_some());
    }

    #[test]
    fn attention_45_grid_verifies_bunny_reduction() {
        let single_tab_ctrl = AttentionBoundaryLedger {
            visible_read_tokens: 46_688,
            human_write_tokens: 450,
            recap_tokens: 0,
            session_switches: 12,
        };
        let bunny_cand = AttentionBoundaryLedger {
            visible_read_tokens: 18_003,
            human_write_tokens: 0,
            recap_tokens: 0,
            session_switches: 0,
        };
        assert!(bunny_cand.is_directionally_superior_45_grid(&single_tab_ctrl));
    }
}
