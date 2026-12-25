//! Whole-System Three-Layer Efficiency Modeling (`arXiv:2612.13801`) &
//! Potential-Based Formal Dense Process Incentive Engine (`Forge / CISPO` + Rattle `AnTT`).

use serde::{Deserialize, Serialize};

/// Model unit price schedule per 1M tokens: `(uncached_input, cached_input, output)` in USD or CNY.
#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct ModelPriceRate {
    pub uncached_per_m: f64,
    pub cached_per_m: f64,
    pub output_per_m: f64,
}

impl ModelPriceRate {
    pub const FRONTIER_ASTRA_OR_OPUS: Self = Self {
        uncached_per_m: 5.0,
        cached_per_m: 0.50,
        output_per_m: 20.0,
    };
    pub const DEEPSEEK_REASONER: Self = Self {
        uncached_per_m: 0.55,
        cached_per_m: 0.14,
        output_per_m: 2.19,
    };
    pub const DEEPSEEK_CHAT_FLASH: Self = Self {
        uncached_per_m: 0.27,
        cached_per_m: 0.07,
        output_per_m: 1.10,
    };
}

/// Token usage of a single model step $j$, matching Eq. (3) & Eq. (4) of `arXiv:2612.13801`.
#[derive(Debug, Default, Copy, Clone, Serialize, Deserialize)]
pub struct StepTokenLedger {
    pub input_total: u64,
    pub cached_prefix_tokens: u64,
    pub output_tokens: u64,
}

impl StepTokenLedger {
    pub fn uncached_input(&self) -> u64 {
        self.input_total.saturating_sub(self.cached_prefix_tokens)
    }

    /// Weighted token cost $\tau$ with $\alpha_u = 1.0, \alpha_c = 0.2, \alpha_o = 4.0$ (Eq. 3).
    pub fn weighted_tau(&self) -> f64 {
        let u = self.uncached_input() as f64;
        let c = self.cached_prefix_tokens as f64;
        let o = self.output_tokens as f64;
        1.0 * u + 0.2 * c + 4.0 * o
    }

    /// Price-weighted monetary cost $\Delta C_{\mathrm{cost}, j}$ (Eq. 4).
    pub fn monetary_cost(&self, rate: ModelPriceRate) -> f64 {
        ((self.uncached_input() as f64) * rate.uncached_per_m
            + (self.cached_prefix_tokens as f64) * rate.cached_per_m
            + (self.output_tokens as f64) * rate.output_per_m)
            / 1_000_000.0
    }
}

/// Attention-layer boundary text ledger & 45-point sensitivity grid converter (Eq. 6 & Eq. 14).
#[derive(Debug, Default, Copy, Clone, Serialize, Deserialize)]
pub struct AttentionBoundaryLedger {
    /// First-exposure shown tokens $O_i^{\mathrm{vis}}$ (hash-deduplicated).
    pub visible_read_tokens: u64,
    /// Follow-up human steering tokens $\mu_i$ after initial prompt.
    pub human_write_tokens: u64,
    /// Multi-task recap tokens $O^{\mathrm{rec}}$.
    pub recap_tokens: u64,
    /// Cross-session focus switches $n_{\mathrm{sw}}$ (`0` inside single DirectorBunny thread).
    pub session_switches: u32,
}

impl AttentionBoundaryLedger {
    /// Converts boundary tokens & switches into active human attention minutes $A$ (Eq. 14).
    /// Reference Example A: `nu_r = 300 tok/min`, `nu_w = 30 tok/min`, `r_bar_sec = 5.0 s`.
    pub fn to_attention_minutes(&self, nu_r: f64, nu_w: f64, r_bar_sec: f64) -> f64 {
        let a_read = (self.visible_read_tokens as f64) / nu_r;
        let a_write = (self.human_write_tokens as f64) / nu_w;
        let a_recap =
            (self.recap_tokens as f64) / nu_r + (self.session_switches as f64) * (r_bar_sec / 60.0);
        a_read + a_write + a_recap
    }

    pub fn example_a_minutes(&self) -> f64 {
        self.to_attention_minutes(300.0, 30.0, 5.0)
    }

    /// Evaluates directional robustness ($A_{\mathrm{cand}} / A_{\mathrm{ctrl}} < 1.0$) across all
    /// 45 human-factors sensitivity combinations in `arXiv:2612.13801` Section 4.2.
    pub fn is_directionally_superior_45_grid(&self, control: &Self) -> bool {
        const NU_R_GRID: [f64; 3] = [200.0, 300.0, 500.0];
        const NU_W_GRID: [f64; 3] = [20.0, 30.0, 60.0];
        const R_SEC_GRID: [f64; 5] = [0.0, 5.0, 15.0, 30.0, 60.0];

        for &nr in &NU_R_GRID {
            for &nw in &NU_W_GRID {
                for &rs in &R_SEC_GRID {
                    let cand_a = self.to_attention_minutes(nr, nw, rs);
                    let ctrl_a = control.to_attention_minutes(nr, nw, rs);
                    if ctrl_a > 0.0 && cand_a >= ctrl_a {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// Leverage-layer break-even reuse threshold $r_c^\ast = (\alpha_c \cdot h_c) / \bar{\Delta}_c$ (Eq. 17).
pub fn break_even_reuse_rate(alpha_c: f64, holding_tokens_hc: f64, mean_saving_delta: f64) -> f64 {
    if mean_saving_delta <= 0.0 {
        return f64::INFINITY;
    }
    (alpha_c * holding_tokens_hc) / mean_saving_delta
}

/// Formal & Domain Potential Vector $\Phi(s_t) \le 0$ (`0.0` = zero defects & zero open proof goals).
#[derive(Debug, Default, Copy, Clone, Serialize, Deserialize)]
pub struct StatePotentialComponents {
    /// Rattle/Compiler type or syntax errors $|\mathcal{E}_t^{\mathrm{type}}|$.
    pub type_or_syntax_errors: u32,
    /// Loops missing invariants $|\mathcal{L}_t^{\mathrm{no\_inv}}|$.
    pub missing_loop_invariants: u32,
    /// Weighted open `AnTT` proof goals $\sum \mathrm{depth}(g)$.
    pub open_proof_goal_weight: u32,
    /// Non-watertight leaky parts (`WT=NO` from `bndrwe/bob` or open DRC nets).
    pub leaky_or_unrouted_count: u32,
    /// Unintended disconnected pieces $|N_{\mathrm{pieces}} - N_{\mathrm{expected}}|$.
    pub piece_mismatch_count: u32,
    /// Sub-millimeter hover/gap or boolean missed-cut warnings from `bob eval`.
    pub proximity_or_missed_cut_warnings: u32,
    /// Coplanar Z-fighting pairs or swept-volume penetration depth (mm).
    pub z_fight_or_penetration_score: f64,
    /// Maximum quaternion unit-norm drift $\max |\|q\|_2 - 1|$.
    pub max_quaternion_norm_drift: f64,
}

impl StatePotentialComponents {
    pub fn phi_proof(&self) -> f64 {
        -((12.0 * self.type_or_syntax_errors as f64)
            + (6.0 * self.missing_loop_invariants as f64)
            + (2.5 * self.open_proof_goal_weight as f64))
    }

    pub fn phi_domain(&self) -> f64 {
        -((15.0 * self.leaky_or_unrouted_count as f64)
            + (8.0 * self.piece_mismatch_count as f64)
            + (4.0 * self.proximity_or_missed_cut_warnings as f64)
            + (20.0 * self.z_fight_or_penetration_score)
            + (50.0 * self.max_quaternion_norm_drift))
    }

    pub fn phi_total(&self) -> f64 {
        self.phi_proof() + self.phi_domain()
    }

    pub fn is_defect_free(&self) -> bool {
        self.type_or_syntax_errors == 0
            && self.missing_loop_invariants == 0
            && self.open_proof_goal_weight == 0
            && self.leaky_or_unrouted_count == 0
            && self.piece_mismatch_count == 0
            && self.proximity_or_missed_cut_warnings == 0
            && self.z_fight_or_penetration_score <= 1.0e-6
            && self.max_quaternion_norm_drift <= 1.0e-6
    }
}

/// Zero-Tolerance Anti-Reward-Hacking AST / Source Guard (`skills/rattle/SKILL.md` compliance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheatViolation {
    ForbiddenEscapeHatch(String),
    SpecHashTampered,
    WeakenedEnsuresContract,
    EmptyArtifactDeletionHack,
}

pub fn scan_for_reward_hacking(
    candidate_code: &str,
    original_spec: Option<&str>,
    expected_spec_hash: Option<[u8; 32]>,
) -> Option<CheatViolation> {
    if let (Some(spec), Some(expected)) = (original_spec, expected_spec_hash) {
        if *blake3::hash(spec.as_bytes()).as_bytes() != expected {
            return Some(CheatViolation::SpecHashTampered);
        }
    }

    // Forbidden Rattle / AnTT proof-bypass tokens
    for forbidden in [
        "proved = False",
        "proved=False",
        "#[unproved]",
        "unproved!",
        "axiom ",
        "axioms ",
        "extern \"C\"",
    ] {
        if candidate_code.contains(forbidden) {
            return Some(CheatViolation::ForbiddenEscapeHatch(forbidden.to_string()));
        }
    }

    if candidate_code.trim().is_empty() {
        return Some(CheatViolation::EmptyArtifactDeletionHack);
    }

    None
}

/// Configuration for the Dense Formal Process Incentive & 3-Tier Stall Controller.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncentivePolicyConfig {
    pub gamma: f64,
    pub beta_shape: f64,
    pub beta_qed: f64,
    pub beta_accept: f64,
    pub max_steps: usize,
    pub stall_window_steps: usize,
    pub enable_tier3_speculative_fork: bool,
    pub speculative_fork_branches: usize,
}

impl Default for IncentivePolicyConfig {
    fn default() -> Self {
        Self {
            gamma: 0.98,
            beta_shape: 1.0,
            beta_qed: 50.0,
            beta_accept: 50.0,
            max_steps: 28,
            stall_window_steps: 3,
            enable_tier3_speculative_fork: true,
            speculative_fork_branches: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnlineEscalationAction {
    ContinueNormal,
    Tier1InjectTacticHint(String),
    Tier2EscalateModelInPlace,
    Tier3RunSpeculativeArenaFork { branches: usize },
    AbortRewardHackingDetected(CheatViolation),
}

/// Evaluates dense step reward $r_t$ under the Anti-Rushed-Failure Bounded Penalty Invariant:
/// $\sum_{t=1}^{T_{\max}} \psi_t^{\mathrm{cost}} \le \psi_{\max} < 0.5 \cdot (\beta_{\mathrm{qed}} + \beta_{\mathrm{accept}})$.
pub struct TrajectoryIncentiveTracker {
    pub config: IncentivePolicyConfig,
    pub potential_history: Vec<f64>,
    pub step_rewards: Vec<f64>,
    pub escalation_stage: u8,
}

impl TrajectoryIncentiveTracker {
    pub fn new(config: IncentivePolicyConfig, initial_potential: f64) -> Self {
        Self {
            config,
            potential_history: vec![initial_potential],
            step_rewards: Vec::new(),
            escalation_stage: 0,
        }
    }

    /// Per-step cost penalty ceiling ensuring total cost penalty across `max_steps`
    /// never exceeds 40% of `(beta_qed + beta_accept)` (strictly `< 50%` anti-rushed-failure bound).
    pub fn max_per_step_cost_penalty(&self) -> f64 {
        let total_budget_cap = 0.40 * (self.config.beta_qed + self.config.beta_accept);
        total_budget_cap / (self.config.max_steps.max(1) as f64)
    }

    pub fn record_step(
        &mut self,
        new_potential: f64,
        raw_step_cost_usd: f64,
        human_interrupted: bool,
        full_bazel_or_gate_proved: bool,
        open_goal_diagnostic: &str,
    ) -> (f64, OnlineEscalationAction) {
        let prev_phi = *self.potential_history.last().unwrap_or(&0.0);
        self.potential_history.push(new_potential);

        // Telescoping potential-based shaping prevents cyclic reward farming!
        let r_shape = self.config.beta_shape * (self.config.gamma * new_potential - prev_phi);
        let r_terminal = if full_bazel_or_gate_proved {
            self.config.beta_qed
        } else {
            0.0
        };

        let raw_penalty = 2.0 * raw_step_cost_usd + if human_interrupted { 1.5 } else { 0.05 };
        let bounded_penalty = raw_penalty.min(self.max_per_step_cost_penalty());

        let r_t = r_shape + r_terminal - bounded_penalty;
        self.step_rewards.push(r_t);

        // Check sliding zero-velocity stall over `stall_window_steps`
        let w = self.config.stall_window_steps.max(1);
        if !full_bazel_or_gate_proved && self.potential_history.len() > w {
            let idx_now = self.potential_history.len() - 1;
            let velocity = (self.potential_history[idx_now] - self.potential_history[idx_now - w])
                / (w as f64);
            if velocity <= 1.0e-9 {
                let action = match self.escalation_stage {
                    0 => {
                        self.escalation_stage = 1;
                        OnlineEscalationAction::Tier1InjectTacticHint(format!(
                            "Stall detected (velocity={velocity:.3}). Strengthen loop invariants first, fix exact line/gap warning ({open_goal_diagnostic}), or extract helper lemma in specs/Lib.antt."
                        ))
                    }
                    1 => {
                        self.escalation_stage = 2;
                        OnlineEscalationAction::Tier2EscalateModelInPlace
                    }
                    _ if self.config.enable_tier3_speculative_fork => {
                        OnlineEscalationAction::Tier3RunSpeculativeArenaFork {
                            branches: self.config.speculative_fork_branches.clamp(2, 5),
                        }
                    }
                    _ => OnlineEscalationAction::Tier2EscalateModelInPlace,
                };
                return (r_t, action);
            } else {
                // Progress resumed — reset stage so future independent hurdles get clean Tier-1 hints
                self.escalation_stage = 0;
            }
        }

        (r_t, OnlineEscalationAction::ContinueNormal)
    }

    /// Computes variance-reduced Reward-to-Go $G_t = \sum_{\tau=t}^{T} \gamma^{\tau - t} r_\tau$
    /// for offline `Forge / CISPO` trajectory exports.
    pub fn compute_rewards_to_go(&self) -> Vec<f64> {
        let mut out = vec![0.0; self.step_rewards.len()];
        let mut running = 0.0;
        for (i, &r) in self.step_rewards.iter().enumerate().rev() {
            running = r + self.config.gamma * running;
            out[i] = running;
        }
        out
    }
}
