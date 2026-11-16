use crate::config::Config;

pub fn common_args(config: &Config) -> Vec<String> {
    let mut args = vec![];
    // Supplying -F also disables the system config. Preserve OpenSSH's normal
    // lookup when using ~/.ssh/config; reserve -F for an explicitly different file.
    if config.ssh_config != Config::default().ssh_config {
        args.extend([
            "-F".into(),
            config.ssh_config.to_string_lossy().into_owned(),
        ]);
    }
    for option in [
        format!("ServerAliveInterval={}", config.keep_alive_seconds),
        format!("ServerAliveCountMax={}", config.keep_alive_count),
        format!("ConnectTimeout={}", config.connect_timeout_seconds),
        "ControlMaster=no".into(),
        "ControlPath=none".into(),
        "ForkAfterAuthentication=no".into(),
        "PermitLocalCommand=no".into(),
    ] {
        args.extend(["-o".into(), option]);
    }
    args
}

#[derive(Default)]
pub struct Backoff {
    attempts: u32,
}
impl Backoff {
    pub fn next(&mut self, max: u64) -> std::time::Duration {
        let seconds = 1u64 << self.attempts.min(16);
        self.attempts = self.attempts.saturating_add(1);
        std::time::Duration::from_secs(seconds.min(max))
    }
    pub fn reset(&mut self) {
        self.attempts = 0;
    }
}

pub fn safe_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(500).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconnect_is_capped_and_resettable() {
        let mut backoff = Backoff::default();
        let delays: Vec<_> = (0..8).map(|_| backoff.next(10).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 10, 10, 10, 10]);
        backoff.reset();
        assert_eq!(backoff.next(10).as_secs(), 1);
    }
}
