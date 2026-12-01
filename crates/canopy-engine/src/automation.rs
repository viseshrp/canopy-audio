use mdr_core::{
    ActiveAudioProfile, AudioProfileGuardState, AutomationAction, AutomationRule,
    AutomationTrigger, DeviceSnapshot, EqPresetId, MdrSession, NcAsmMode,
};
use tracing::{info, warn};

#[derive(Default)]
pub struct AutomationEngine {
    active_rule_id: Option<String>,
    saved_nc_asm: Option<NcAsmMode>,
    saved_eq_preset: Option<EqPresetId>,
    saved_speak_to_chat: Option<bool>,
    should_restore: bool,
}

impl AutomationEngine {
    pub async fn evaluate(
        &mut self,
        guard: &AudioProfileGuardState,
        rules: &[AutomationRule],
        session: &MdrSession,
        snapshot: &DeviceSnapshot,
    ) {
        let matched_rule = rules.iter().find(|rule| {
            if !rule.enabled {
                return false;
            }
            match &rule.trigger {
                AutomationTrigger::HfpCallActive => {
                    guard.active_profile == ActiveAudioProfile::HfpHandsfree
                }
                AutomationTrigger::ProcessRunning { process_names } => {
                    guard.hfp_active_capture_processes.iter().any(|proc| {
                        let lower = proc.process_name.to_lowercase();
                        process_names
                            .iter()
                            .any(|wanted| !wanted.is_empty() && lower.contains(&wanted.to_lowercase()))
                    })
                }
                AutomationTrigger::Hotkey { .. } => false,
            }
        });

        match (self.active_rule_id.as_deref(), matched_rule) {
            (None, Some(rule)) => {
                info!("Automation rule triggered: {}", rule.name);
                self.active_rule_id = Some(rule.id.clone());
                self.saved_nc_asm = snapshot.nc_asm;
                self.saved_eq_preset = snapshot.eq_preset;
                self.saved_speak_to_chat = snapshot.speak_to_chat.as_ref().map(|s| s.enabled);
                self.should_restore = rule.action.restore_previous_on_exit.unwrap_or(false);
                Self::apply_action(&rule.action, session).await;
            }
            (Some(_), None) => {
                let restore = self.should_restore;
                let prev_nc = self.saved_nc_asm.take();
                let prev_eq = self.saved_eq_preset.take();
                let prev_stc = self.saved_speak_to_chat.take();
                self.active_rule_id = None;
                self.should_restore = false;

                if restore {
                    if let Some(nc) = prev_nc {
                        if let Err(e) = session.set_nc_asm(nc).await {
                            warn!("failed to restore NC/ASM: {e}");
                        }
                    }
                    if let Some(eq) = prev_eq {
                        if let Err(e) = session.set_eq_preset(eq).await {
                            warn!("failed to restore EQ: {e}");
                        }
                    }
                    if let Some(stc) = prev_stc {
                        if let Err(e) = session.set_speak_to_chat_enabled(stc).await {
                            warn!("failed to restore Speak-to-Chat: {e}");
                        }
                    }
                }
            }
            _ => {}
        }
    }

    async fn apply_action(action: &AutomationAction, session: &MdrSession) {
        if let Some(nc) = action.nc_asm {
            let _ = session.set_nc_asm(nc).await;
        }
        if let Some(eq) = action.eq_preset {
            let _ = session.set_eq_preset(eq).await;
        }
        if let Some(stc) = action.speak_to_chat_enabled {
            let _ = session.set_speak_to_chat_enabled(stc).await;
        }
    }
}
