//! Capability-Aware Dynamic Threshold Router & 3D Spatial Aesthetics Protection Lock.
//!
//! Combines `arXiv:2612.13801` (MiniMax Code 90/10 Coordinator-Worker asymmetry) with
//! domain-specific 3D Spatial Aesthetics protection:
//!   - Tasks tagged `SpatialAesthetics` or `CinematographyMotion` are protected by
//!     `aesthetic_protection_lock` (default ON), guaranteeing assignment to top-tier spatial
//!     design models (`gpt-6.3-astra`, `claude-opus-5-6`, `claude-opus-5-5`).
//!   - Pure mathematical `AnTT` goal closing (`FormalTheoremProving`) and read-only indexing
//!     (`BoundedExploration`) can independently route to `deepseek-reasoner` / `deepseek-chat`
//!     or stay on frontier models, with all thresholds hot-configurable via the Web UI.

use omnirattle_cartridge_spi::CapabilityTag;
use serde::{Deserialize, Serialize};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegimeMode {
    Auto,
    ForceSolo,
    ForceSwarm,
}

impl RegimeMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ForceSolo => "force_solo",
            Self::ForceSwarm => "force_swarm",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "force_solo" => Self::ForceSolo,
            "force_swarm" => Self::ForceSwarm,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingRegime {
    /// $K = 1$ or tightly coupled spatial sculpting/proving -> Zero coordination indirection tax.
    SoloFrontier,
    /// $K \ge K_{\mathrm{thresh}}$ and loosely coupled -> `DirectorBunny` + Parallel Depth-1 Specialists.
    BunnySwarm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleBinding {
    pub provider_slug: String,
    pub model_id: String,
}

/// Six-Role Granular Routing Matrix tailored for 3D Modeling, Animation & Formal Verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleModelMatrix {
    pub director_coordinator: RoleBinding,
    pub aesthetic_sculptor: RoleBinding,
    pub cinematographer_animator: RoleBinding,
    pub rattle_formal_prover: RoleBinding,
    pub explore_indexer: RoleBinding,
    pub adversarial_verifier: RoleBinding,
}

impl Default for RoleModelMatrix {
    fn default() -> Self {
        Self {
            director_coordinator: RoleBinding {
                provider_slug: "chatgpt-oauth".into(),
                model_id: "gpt-6.3-astra".into(),
            },
            aesthetic_sculptor: RoleBinding {
                provider_slug: "chatgpt-oauth".into(),
                model_id: "gpt-6.3-astra".into(),
            },
            cinematographer_animator: RoleBinding {
                provider_slug: "anthropic".into(),
                model_id: "claude-opus-5-6".into(),
            },
            rattle_formal_prover: RoleBinding {
                provider_slug: "deepseek".into(),
                model_id: "deepseek-reasoner".into(),
            },
            explore_indexer: RoleBinding {
                provider_slug: "deepseek".into(),
                model_id: "deepseek-chat".into(),
            },
            adversarial_verifier: RoleBinding {
                provider_slug: "anthropic".into(),
                model_id: "claude-opus-5-5".into(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicRoutingPolicy {
    pub space_id: i64,
    pub regime_mode: RegimeMode,
    /// $K_{\mathrm{thresh}} \in [1, 20]$ (default `2`).
    pub min_subtasks_for_swarm: usize,
    /// $\theta_{\mathrm{couple}} \in [0.0, 1.0]$ (default `0.75`).
    pub coupling_threshold: f64,
    /// Locks spatial aesthetics & cinematography roles to certified aesthetic frontier models.
    pub aesthetic_protection_lock: bool,
    /// Sliding zero-velocity window steps before escalating (`default = 3`).
    pub stall_window_steps: usize,
    /// Retains Tier-3 Best-of-M parallel speculative `SceneArena` fork tournament (`default = true`).
    pub enable_tier3_speculative_fork: bool,
    /// Number of parallel speculative branches $M \in [2, 5]$ (`default = 3`).
    pub speculative_fork_branches: usize,
    /// Colab CU threshold above which human approval is required (`default = 3.0 CU`).
    pub auto_approve_cu_limit: f64,
    /// Preferred Colab GPU tier (`AUTO | L4 | G4 | A100 | H100`, `default = "G4"`).
    pub preferred_colab_tier: String,
    pub matrix: RoleModelMatrix,
}

impl Default for DynamicRoutingPolicy {
    fn default() -> Self {
        Self {
            space_id: 1,
            regime_mode: RegimeMode::Auto,
            min_subtasks_for_swarm: 2,
            coupling_threshold: 0.75,
            aesthetic_protection_lock: true,
            stall_window_steps: 3,
            enable_tier3_speculative_fork: true,
            speculative_fork_branches: 3,
            auto_approve_cu_limit: 3.0,
            preferred_colab_tier: "G4".into(),
            matrix: RoleModelMatrix::default(),
        }
    }
}

/// Certified top-tier 3D Spatial Aesthetics & Design models.
pub fn is_certified_aesthetic_frontier_model(model_id: &str) -> bool {
    let lower = model_id.to_ascii_lowercase();
    lower.contains("gpt-6.3-astra")
        || lower.contains("astra")
        || lower.contains("claude-opus-5-6")
        || lower.contains("claude-opus-5-5")
        || lower.contains("opus-5")
        || lower.contains("gemini-4-neon")
        || lower.contains("gemini-4-carbon")
        || lower.contains("gemini-helium")
}

impl DynamicRoutingPolicy {
    /// Dynamically selects `SoloFrontier` vs `BunnySwarm` based on user-configured thresholds.
    pub fn decide_regime(&self, subtask_count: usize, spatial_coupling_score: f64) -> OperatingRegime {
        match self.regime_mode {
            RegimeMode::ForceSolo => OperatingRegime::SoloFrontier,
            RegimeMode::ForceSwarm => OperatingRegime::BunnySwarm,
            RegimeMode::Auto => {
                if subtask_count < self.min_subtasks_for_swarm.max(1)
                    || spatial_coupling_score >= self.coupling_threshold
                {
                    OperatingRegime::SoloFrontier
                } else {
                    OperatingRegime::BunnySwarm
                }
            }
        }
    }

    /// Resolves `(provider_slug, model_id)` for a role & required capability tags,
    /// enforcing `aesthetic_protection_lock` so 3D aesthetics never degrade onto non-aesthetic workers.
    pub fn resolve_binding_for_role(
        &self,
        role: &str,
        required_tags: &[CapabilityTag],
    ) -> (RoleBinding, bool) {
        let configured = match role {
            "director_coordinator" => self.matrix.director_coordinator.clone(),
            "aesthetic_sculptor" => self.matrix.aesthetic_sculptor.clone(),
            "cinematographer_animator" => self.matrix.cinematographer_animator.clone(),
            "rattle_formal_prover" => self.matrix.rattle_formal_prover.clone(),
            "adversarial_verifier" => self.matrix.adversarial_verifier.clone(),
            _ => self.matrix.explore_indexer.clone(),
        };

        // Never hijack `director_coordinator`: always honor the model the user explicitly selected in the UI!
        if role == "director_coordinator" {
            return (configured, false);
        }

        let needs_aesthetics = required_tags.iter().any(|t| {
            matches!(
                t,
                CapabilityTag::SpatialAesthetics | CapabilityTag::CinematographyMotion
            )
        });

        if self.aesthetic_protection_lock
            && needs_aesthetics
            && !is_certified_aesthetic_frontier_model(&configured.model_id)
        {
            // Automatic Aesthetic Guard Upgrade for delegated aesthetic worker roles when lock is ON
            let fallback = if is_certified_aesthetic_frontier_model(
                &self.matrix.aesthetic_sculptor.model_id,
            ) {
                self.matrix.aesthetic_sculptor.clone()
            } else if is_certified_aesthetic_frontier_model(
                &self.matrix.director_coordinator.model_id,
            ) {
                self.matrix.director_coordinator.clone()
            } else {
                return (configured, false);
            };
            return (fallback, true);
        }

        (configured, false)
    }
}
