use std::time::{Duration, Instant};

const ACTIONS: [(&str, &str); 4] = [
    ("锁定屏幕", "lock"),
    ("睡眠", "sleep"),
    ("重启", "restart"),
    ("关机", "shutdown"),
];
pub const TIMEOUT_MS: u32 = 3000;

#[derive(Default, Clone, Debug)]
pub struct QuickPower {
    armed: Option<(usize, Instant)>,
}

impl QuickPower {
    pub fn label(&self, index: usize) -> String {
        let label = ACTIONS[index].0;
        if self.armed.is_some_and(|(i, _)| i == index) {
            format!("再次确认{label}")
        } else {
            label.to_string()
        }
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if self.armed.is_some_and(|(_, t)| {
            now.saturating_duration_since(t) >= Duration::from_millis(TIMEOUT_MS.into())
        }) {
            self.armed = None;
        }
        self.armed.is_none()
    }

    pub fn activate(&mut self, index: usize, repeat: bool, now: Instant) -> Option<&'static str> {
        let (_, command) = *ACTIONS.get(index)?;
        if repeat {
            return None;
        }
        self.expire(now);
        if let Some((i, t)) = self.armed
            && i == index
        {
            if now.saturating_duration_since(t) < Duration::from_millis(300) {
                return None;
            }
            self.armed = None;
            return Some(command);
        }
        self.armed = Some((index, now));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_two_separate_activations_without_running_commands() {
        let t = Instant::now();
        for (i, (name, command)) in ACTIONS.into_iter().enumerate() {
            let mut power = QuickPower::default();
            assert_eq!(power.label(i), name);
            assert_eq!(power.activate(i, false, t), None);
            assert_ne!(power.label(i), name);
            assert_eq!(
                power.activate(i, false, t + Duration::from_millis(80)),
                None
            );
            assert_eq!(
                power.activate(i, true, t + Duration::from_millis(500)),
                None
            );
            assert_eq!(
                power.activate(i, false, t + Duration::from_millis(700)),
                Some(command)
            );
            assert_eq!(power.label(i), name);
            assert_eq!(power.activate(i, false, t + Duration::from_secs(1)), None);
        }
    }

    #[test]
    fn changing_action_expiry_and_reopening_reset_confirmation() {
        let t = Instant::now();
        let mut power = QuickPower::default();
        assert_eq!(power.activate(3, false, t), None);
        assert_eq!(power.activate(2, false, t + Duration::from_secs(1)), None);
        assert_eq!(power.activate(3, false, t + Duration::from_secs(2)), None);
        assert_eq!(power.activate(3, false, t + Duration::from_secs(5)), None);
        assert_eq!(
            QuickPower::default().activate(3, false, t + Duration::from_secs(6)),
            None
        );
        assert_eq!(power.activate(4, false, t + Duration::from_secs(6)), None);
    }
}
